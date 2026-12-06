#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

//! Minimal helpers for reading and writing Anki `.apkg` ZIP archives.
//!
//! `.apkg` files are plain ZIP archives. This crate provides three functions
//! used by `vesta-refine` when modifying existing packages. Flashcard creation
//! uses a separate streaming writer with an explicit media manifest:
//!
//! - [`unzip_to`]: extract a ZIP archive into a directory.
//! - [`extract_file_from_zip`]: extract a single entry from a ZIP archive.
//! - [`zip_from_dir`]: create a ZIP archive from the flat contents of a directory.

pub use zip;

use std::fs;
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::Path;

const DEFAULT_MAX_ZIP_FILE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const DEFAULT_MAX_ZIP_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const DEFAULT_MAX_ZIP_ENTRIES: usize = 100_000;
const DEFAULT_MAX_MEDIA_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;

const MEDIA_EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "ogg", "opus", "flac", "aac", "jpg", "jpeg", "png", "webp", "avif", "gif", "mp4",
    "mkv", "avi", "mov", "webm", "ttf", "otf", "woff", "woff2",
];

fn copy_entry_bounded(
    entry: &mut impl Read,
    writer: &mut impl Write,
    declared_size: u64,
    max_entry_bytes: u64,
    total_written: &mut u64,
    max_total_bytes: u64,
) -> Result<(), String> {
    if declared_size > max_entry_bytes {
        return Err(format!(
            "ZIP entry exceeds max allowed uncompressed size ({declared_size} > {max_entry_bytes} bytes)"
        ));
    }
    let remaining_total = max_total_bytes.saturating_sub(*total_written);
    if declared_size > remaining_total {
        return Err(format!(
            "ZIP archive exceeds max total uncompressed size ({max_total_bytes} bytes)"
        ));
    }
    let entry_cap = max_entry_bytes.min(remaining_total);
    let mut limited = entry.take(entry_cap.saturating_add(1));
    let copied =
        io::copy(&mut limited, writer).map_err(|e| format!("Error writing extracted file: {e}"))?;
    if copied > entry_cap {
        return Err(format!(
            "ZIP entry decompressed payload exceeds safety limit ({entry_cap} bytes)"
        ));
    }
    *total_written = total_written
        .checked_add(copied)
        .ok_or_else(|| "ZIP archive total size overflow".to_string())?;
    Ok(())
}

fn is_media_extension(ext: &str) -> bool {
    MEDIA_EXTENSIONS
        .iter()
        .any(|candidate| ext.eq_ignore_ascii_case(candidate))
}

/// Extract the ZIP archive at `zip_path` into `dest_dir`.
///
/// Existing files in `dest_dir` are overwritten. Subdirectories found inside
/// the archive are created as needed. Existing symlinks inside the destination
/// are rejected. Files are replaced rather than truncated through hard links.
/// The caller must exclusively own the destination during extraction: this is
/// not a sandbox against another process concurrently replacing directories.
pub fn unzip_to(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    unzip_to_with_limit(
        zip_path,
        dest_dir,
        DEFAULT_MAX_ZIP_FILE_BYTES,
        DEFAULT_MAX_ZIP_TOTAL_BYTES,
        DEFAULT_MAX_ZIP_ENTRIES,
    )
}

fn unzip_to_with_limit(
    zip_path: &Path,
    dest_dir: &Path,
    max_entry_bytes: u64,
    max_total_bytes: u64,
    max_entries: usize,
) -> Result<(), String> {
    let file = fs::File::open(zip_path).map_err(|e| format!("Cannot open ZIP archive: {e}"))?;
    let reader = BufReader::with_capacity(128 * 1024, file);
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|e| format!("Invalid ZIP archive: {e}"))?;
    if archive.len() > max_entries {
        return Err(format!(
            "ZIP archive exceeds max allowed entry count ({} > {max_entries})",
            archive.len()
        ));
    }
    ensure_directory(dest_dir)?;
    let root = fs::canonicalize(dest_dir).map_err(|error| error.to_string())?;
    let mut total_written: u64 = 0;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("ZIP index error: {e}"))?;
        let relative = match entry.enclosed_name() {
            Some(path) => path,
            None => continue,
        };
        let outpath = root.join(&relative);
        let directories = if entry.is_dir() {
            relative.as_path()
        } else {
            relative.parent().unwrap_or(Path::new(""))
        };
        let mut parent = root.clone();
        for component in directories.components() {
            parent.push(component);
            ensure_directory(&parent)?;
        }

        if entry.is_dir() {
            continue;
        } else {
            match fs::symlink_metadata(&outpath) {
                Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => {
                    return Err(format!(
                        "Unsafe extraction destination: {}",
                        outpath.display()
                    ));
                }
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(error.to_string());
                }
                _ => {}
            }
            let mut outfile = tempfile::NamedTempFile::new_in(&parent)
                .map_err(|e| format!("Cannot create extracted file: {e}"))?;
            let mut writer = BufWriter::with_capacity(128 * 1024, outfile.as_file_mut());
            let declared_size = entry.size();
            copy_entry_bounded(
                &mut entry,
                &mut writer,
                declared_size,
                max_entry_bytes,
                &mut total_written,
                max_total_bytes,
            )?;
            writer
                .flush()
                .map_err(|e| format!("Error flushing extracted file: {e}"))?;
            drop(writer);
            outfile
                .persist(&outpath)
                .map_err(|error| format!("Cannot publish extracted file: {error}"))?;
        }
    }
    Ok(())
}

/// Extract a single entry `entry_name` from the ZIP archive at `zip_path` into `dest_path`.
///
/// Returns an error if the archive cannot be opened or if the entry is not found.
pub fn extract_file_from_zip(
    zip_path: &Path,
    entry_name: &str,
    dest_path: &Path,
) -> Result<(), String> {
    extract_file_from_zip_with_limit(zip_path, entry_name, dest_path, DEFAULT_MAX_ZIP_FILE_BYTES)
}

fn extract_file_from_zip_with_limit(
    zip_path: &Path,
    entry_name: &str,
    dest_path: &Path,
    max_entry_bytes: u64,
) -> Result<(), String> {
    let file = fs::File::open(zip_path).map_err(|e| format!("Cannot open ZIP archive: {e}"))?;
    let reader = BufReader::with_capacity(128 * 1024, file);
    let mut archive =
        zip::ZipArchive::new(reader).map_err(|e| format!("Invalid ZIP archive: {e}"))?;
    let mut entry = archive
        .by_name(entry_name)
        .map_err(|e| format!("Entry '{entry_name}' not found in ZIP archive: {e}"))?;
    if entry.is_dir() {
        return Err(format!("ZIP entry '{entry_name}' is a directory"));
    }

    let parent = dest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure_directory(parent)?;

    match fs::symlink_metadata(dest_path) {
        Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => {
            return Err(format!(
                "Unsafe extraction destination: {}",
                dest_path.display()
            ));
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(error.to_string());
        }
        _ => {}
    }

    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("Cannot create temporary extracted file: {e}"))?;
    let mut writer = BufWriter::with_capacity(128 * 1024, temporary.as_file_mut());
    let mut total_written = 0u64;
    let declared_size = entry.size();
    copy_entry_bounded(
        &mut entry,
        &mut writer,
        declared_size,
        max_entry_bytes,
        &mut total_written,
        max_entry_bytes,
    )?;
    writer
        .flush()
        .map_err(|e| format!("Error flushing extracted file: {e}"))?;
    drop(writer);
    temporary
        .persist(dest_path)
        .map_err(|e| format!("Cannot publish extracted file: {}", e.error))?;
    Ok(())
}

fn ensure_directory(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(format!("Unsafe extraction directory: {}", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(path).map_err(|error| error.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Create a ZIP archive at `zip_path` containing every *file* (non-recursive)
/// directly inside `src_dir`.
///
/// Pre-compressed media files use Stored (0 compression) to save CPU/time,
/// while other files use Deflate.
pub fn zip_from_dir(src_dir: &Path, zip_path: &Path) -> Result<(), String> {
    let parent = zip_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("Cannot create output ZIP: {e}"))?;
    let same_directory = fs::canonicalize(src_dir).map_err(|e| e.to_string())?
        == fs::canonicalize(parent).map_err(|e| e.to_string())?;
    let zip_path_exists = fs::symlink_metadata(zip_path).is_ok();
    let temporary_name = temporary.path().file_name().map(|name| name.to_owned());
    let writer = BufWriter::with_capacity(256 * 1024, temporary.as_file_mut());
    let mut zip = zip::ZipWriter::new(writer).set_auto_large_file();
    let options_deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let options_stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);

    let media_map = read_media_manifest(&src_dir.join("media"), DEFAULT_MAX_MEDIA_MANIFEST_BYTES)?;

    let entries =
        fs::read_dir(src_dir).map_err(|e| format!("Cannot read source directory: {e}"))?;
    let mut files_to_pack: Vec<(String, std::path::PathBuf)> = Vec::new();

    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Cannot inspect source file: {e}"))?;
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let path = entry.path();
        if is_excluded_archive_path(
            &path,
            same_directory,
            temporary_name.as_deref(),
            zip_path,
            zip_path_exists,
        ) {
            continue;
        }
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "Invalid filename in source directory".to_string())?
            .to_owned();
        files_to_pack.push((filename, path));
    }

    files_to_pack.sort_by(|a, b| a.0.cmp(&b.0));

    for (filename, path) in files_to_pack {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let is_media = if is_media_extension(ext) {
            true
        } else if ext.is_empty() {
            media_map
                .as_ref()
                .and_then(|m| m.get(&filename))
                .map(|logical_name| {
                    let logical_ext = Path::new(logical_name)
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("");
                    is_media_extension(logical_ext)
                })
                .unwrap_or(false)
        } else {
            false
        };
        let opt = if is_media {
            options_stored
        } else {
            options_deflated
        };
        zip.start_file(&filename, opt)
            .map_err(|e| format!("ZIP start_file error: {e}"))?;
        let f = fs::File::open(&path).map_err(|e| format!("Cannot read source file: {e}"))?;
        let mut reader = BufReader::with_capacity(128 * 1024, f);
        io::copy(&mut reader, &mut zip).map_err(|e| format!("ZIP copy error: {e}"))?;
    }

    finish_zip(zip)?;
    if let Ok(metadata) = fs::metadata(zip_path) {
        temporary
            .as_file()
            .set_permissions(metadata.permissions())
            .map_err(|e| e.to_string())?;
    }
    temporary
        .as_file()
        .sync_all()
        .map_err(|e| format!("ZIP sync error: {e}"))?;
    temporary
        .persist(zip_path)
        .map_err(|e| format!("Cannot publish ZIP: {}", e.error))?;
    Ok(())
}

fn read_media_manifest(
    media_path: &Path,
    max_bytes: u64,
) -> Result<Option<std::collections::HashMap<String, String>>, String> {
    let meta = match fs::symlink_metadata(media_path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Cannot inspect media manifest: {error}")),
    };
    if meta.file_type().is_symlink() {
        return Err(format!(
            "Refusing to read symlinked media manifest: {}",
            media_path.display()
        ));
    }
    if !meta.is_file() {
        return Ok(None);
    }
    let file =
        fs::File::open(media_path).map_err(|e| format!("Cannot open media manifest: {e}"))?;
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Cannot read media manifest: {e}"))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!(
            "Media manifest exceeds max allowed size ({max_bytes} bytes)"
        ));
    }
    let map =
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid media manifest JSON: {e}"))?;
    Ok(Some(map))
}

fn is_excluded_archive_path(
    path: &Path,
    same_directory: bool,
    temporary_name: Option<&std::ffi::OsStr>,
    zip_path: &Path,
    zip_path_exists: bool,
) -> bool {
    // An archive in its source directory must not include itself, its
    // previous version, or the temporary archive being written.
    if same_directory {
        let name = path.file_name();
        if name == temporary_name || name == zip_path.file_name() {
            return true;
        }
        if let (Some(a), Some(b)) = (
            name.and_then(|n| n.to_str()),
            zip_path.file_name().and_then(|n| n.to_str()),
        ) && a.eq_ignore_ascii_case(b)
        {
            return true;
        }
    }
    zip_path_exists && same_file::is_same_file(path, zip_path).unwrap_or(false)
}

fn finish_zip<W: Write + Seek>(zip: zip::ZipWriter<W>) -> Result<(), String> {
    let mut writer = zip.finish().map_err(|e| format!("ZIP finish error: {e}"))?;
    // BufWriter's Drop ignores flush errors; success must include this flush.
    writer.flush().map_err(|e| format!("ZIP flush error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn malformed_archives_do_not_publish_output() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("input.apkg");
        let output = dir.path().join("output");
        fs::create_dir(&output).unwrap();
        for bytes in [b"".as_slice(), b"PK\x03\x04", b"not UTF-8: \xff"] {
            fs::write(&archive, bytes).unwrap();
            assert!(unzip_to(&archive, &output).is_err());
            assert!(
                extract_file_from_zip(&archive, "collection.anki2", &output.join("collection"))
                    .is_err()
            );
            assert_eq!(fs::read_dir(&output).unwrap().count(), 0);
        }
    }

    #[test]
    fn extraction_skips_members_outside_the_destination() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("input.apkg");
        let output = dir.path().join("output");
        let sentinel = dir.path().join("existing");
        fs::write(&sentinel, b"keep").unwrap();
        let mut writer = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        writer
            .start_file("../existing", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"replace").unwrap();
        writer.finish().unwrap();

        unzip_to(&archive, &output).unwrap();
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&output).unwrap().count(), 0);
    }

    #[test]
    fn test_is_media_extension() {
        assert!(is_media_extension("mp3"));
        assert!(is_media_extension("MP3"));
        assert!(!is_media_extension("wav"));
        assert!(is_media_extension("webp"));
        assert!(is_media_extension("avif"));
        assert!(is_media_extension("jpg"));
        assert!(is_media_extension("mp4"));
        assert!(is_media_extension("ttf"));

        assert!(!is_media_extension("txt"));
        assert!(!is_media_extension("json"));
        assert!(!is_media_extension("anki2"));
        assert!(!is_media_extension(""));
    }

    #[test]
    fn round_trip() {
        let src = tempfile::tempdir().unwrap();
        let mut f = fs::File::create(src.path().join("hello.txt")).unwrap();
        f.write_all(b"hello apkg").unwrap();

        let mut f_media = fs::File::create(src.path().join("audio.mp3")).unwrap();
        f_media.write_all(b"fake audio data").unwrap();

        let zip_path = src.path().join("out.zip");
        zip_from_dir(src.path(), &zip_path).unwrap();
        assert!(zip_path.exists());

        // Verify compression methods in the created zip archive
        let zip_file = fs::File::open(&zip_path).unwrap();
        let mut archive = zip::ZipArchive::new(zip_file).unwrap();
        for i in 0..archive.len() {
            let entry = archive.by_index(i).unwrap();
            if entry.name().unwrap() == "audio.mp3" {
                assert_eq!(entry.compression(), zip::CompressionMethod::Stored);
            } else if entry.name().unwrap() == "hello.txt" {
                assert_eq!(entry.compression(), zip::CompressionMethod::Deflated);
            }
        }

        let dest = tempfile::tempdir().unwrap();
        unzip_to(&zip_path, dest.path()).unwrap();
        let content = fs::read_to_string(dest.path().join("hello.txt")).unwrap();
        assert_eq!(content, "hello apkg");
        let media_content = fs::read(dest.path().join("audio.mp3")).unwrap();
        assert_eq!(media_content, b"fake audio data");
    }

    #[test]
    fn numbered_anki_media_uses_stored_compression() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("collection.anki2"), b"sqlite content").unwrap();
        let media_json = serde_json::json!({
            "0": "clip.mp3",
            "1": "img.webp",
            "2": "notes.txt"
        });
        fs::write(dir.path().join("media"), media_json.to_string()).unwrap();
        fs::write(dir.path().join("0"), b"audio data").unwrap();
        fs::write(dir.path().join("1"), b"image data").unwrap();
        fs::write(dir.path().join("2"), b"text data").unwrap();

        let zip_path = dir.path().join("deck.apkg");
        zip_from_dir(dir.path(), &zip_path).unwrap();

        let zip_file = fs::File::open(&zip_path).unwrap();
        let mut archive = zip::ZipArchive::new(zip_file).unwrap();

        let mut get_method =
            |name: &str| -> zip::CompressionMethod { archive.by_name(name).unwrap().compression() };

        assert_eq!(get_method("0"), zip::CompressionMethod::Stored);
        assert_eq!(get_method("1"), zip::CompressionMethod::Stored);
        assert_eq!(get_method("2"), zip::CompressionMethod::Deflated);
        assert_eq!(
            get_method("collection.anki2"),
            zip::CompressionMethod::Deflated
        );
        assert_eq!(get_method("media"), zip::CompressionMethod::Deflated);
    }

    #[test]
    fn extract_file_from_zip_extracts_only_target_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("collection.anki2"), b"sqlite db").unwrap();
        fs::write(dir.path().join("0"), b"large audio file").unwrap();

        let zip_path = dir.path().join("test.apkg");
        zip_from_dir(dir.path(), &zip_path).unwrap();

        let out_dir = tempfile::tempdir().unwrap();
        let target_db = out_dir.path().join("collection.anki2");
        extract_file_from_zip(&zip_path, "collection.anki2", &target_db).unwrap();

        assert_eq!(fs::read(&target_db).unwrap(), b"sqlite db");
        assert!(!out_dir.path().join("0").exists());

        // Error on missing entry
        let missing = out_dir.path().join("missing.txt");
        assert!(extract_file_from_zip(&zip_path, "nonexistent", &missing).is_err());
    }
}

#[cfg(test)]
mod regression_tests {
    use super::*;

    fn archive_with_file(path: &Path, name: &str) {
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"new contents").unwrap();
        zip.finish().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn extraction_rejects_existing_file_and_directory_symlinks() {
        use std::os::unix::fs::symlink;
        let work = tempfile::tempdir().unwrap();
        let outside = work.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let original = outside.join("sentinel");
        fs::write(&original, b"original").unwrap();
        let dest = work.path().join("dest");
        fs::create_dir(&dest).unwrap();
        let archive = work.path().join("input.zip");
        symlink(&outside, dest.join("linked")).unwrap();
        archive_with_file(&archive, "linked/sentinel");
        assert!(unzip_to(&archive, &dest).is_err());
        symlink(&original, dest.join("file")).unwrap();
        archive_with_file(&archive, "file");
        assert!(unzip_to(&archive, &dest).is_err());
        assert_eq!(fs::read(&original).unwrap(), b"original");
    }

    #[test]
    fn extraction_replaces_hard_links_and_creates_nested_directories() {
        let work = tempfile::tempdir().unwrap();
        let original = work.path().join("original");
        fs::write(&original, b"original").unwrap();
        let dest = work.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::hard_link(&original, dest.join("linked")).unwrap();
        let archive = work.path().join("input.zip");
        archive_with_file(&archive, "linked");
        unzip_to(&archive, &dest).unwrap();
        assert_eq!(fs::read(&original).unwrap(), b"original");
        assert_eq!(fs::read(dest.join("linked")).unwrap(), b"new contents");
        archive_with_file(&archive, "nested/folder/file");
        unzip_to(&archive, &dest).unwrap();
        assert_eq!(
            fs::read(dest.join("nested/folder/file")).unwrap(),
            b"new contents"
        );
    }

    #[test]
    fn archives_in_the_source_directory_do_not_include_themselves() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("export.apkg");
        fs::write(directory.path().join("hello.txt"), "hello").unwrap();
        for _ in 0..2 {
            zip_from_dir(directory.path(), &output).unwrap();
            let mut archive = zip::ZipArchive::new(fs::File::open(&output).unwrap()).unwrap();
            assert_eq!(archive.len(), 1);
            assert_eq!(archive.by_index(0).unwrap().name().unwrap(), "hello.txt");
        }
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
    }

    #[test]
    fn missing_source_preserves_an_existing_archive() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("export.apkg");
        fs::write(&output, "existing export").unwrap();
        assert!(zip_from_dir(&directory.path().join("missing"), &output).is_err());
        assert_eq!(fs::read_to_string(&output).unwrap(), "existing export");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn archive_completion_propagates_final_flush_errors() {
        struct FailingFlush(std::io::Cursor<Vec<u8>>);
        impl Write for FailingFlush {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.write(bytes)
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(io::Error::other("disk flush failed"))
            }
        }
        impl Seek for FailingFlush {
            fn seek(&mut self, position: io::SeekFrom) -> io::Result<u64> {
                self.0.seek(position)
            }
        }
        let mut zip = zip::ZipWriter::new(FailingFlush(std::io::Cursor::new(Vec::new())));
        zip.start_file("hello.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"hello").unwrap();
        assert!(finish_zip(zip).unwrap_err().contains("disk flush failed"));
    }

    #[test]
    fn extraction_rejects_oversized_payload_against_limit() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("bomb.zip");
        {
            let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
            zip.start_file("big.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&vec![b'A'; 4096]).unwrap();
            zip.finish().unwrap();
        }
        let dest = dir.path().join("out");
        let err =
            unzip_to_with_limit(&archive, &dest, 1024, 2048, DEFAULT_MAX_ZIP_ENTRIES).unwrap_err();
        assert!(err.contains("exceeds"), "{err}");

        let single_dest = dir.path().join("single.txt");
        let single_err =
            extract_file_from_zip_with_limit(&archive, "big.txt", &single_dest, 1024).unwrap_err();
        assert!(single_err.contains("exceeds"), "{single_err}");
    }

    #[test]
    fn extraction_rejects_archives_exceeding_entry_limit() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("many.zip");
        {
            let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
            for i in 0..3 {
                zip.start_file(
                    format!("file_{i}.txt"),
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
                zip.write_all(b"x").unwrap();
            }
            zip.finish().unwrap();
        }
        let dest = dir.path().join("out");
        let err = unzip_to_with_limit(&archive, &dest, 1024, 4096, 2).unwrap_err();
        assert!(err.contains("entry count"), "{err}");
        assert!(!dest.exists());
    }

    #[test]
    fn extract_file_from_zip_rejects_directory_entries_and_unsafe_destinations() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("dirs.zip");
        {
            let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
            zip.add_directory("folder/", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.start_file("note.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"hello").unwrap();
            zip.finish().unwrap();
        }

        let file_dest = dir.path().join("folder_as_file");
        let dir_err = extract_file_from_zip(&archive, "folder/", &file_dest).unwrap_err();
        assert!(dir_err.contains("directory"), "{dir_err}");

        let existing_dir = dir.path().join("existing_dir");
        fs::create_dir(&existing_dir).unwrap();
        let dest_err = extract_file_from_zip(&archive, "note.txt", &existing_dir).unwrap_err();
        assert!(
            dest_err.contains("Unsafe extraction destination"),
            "{dest_err}"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = dir.path().join("outside.txt");
            fs::write(&outside, b"keep").unwrap();
            let link_dest = dir.path().join("link.txt");
            symlink(&outside, &link_dest).unwrap();
            let link_err = extract_file_from_zip(&archive, "note.txt", &link_dest).unwrap_err();
            assert!(
                link_err.contains("Unsafe extraction destination"),
                "{link_err}"
            );
            assert_eq!(fs::read(&outside).unwrap(), b"keep");
        }
    }

    #[cfg(unix)]
    #[test]
    fn zip_from_dir_rejects_symlinked_media_manifest() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir(&src).unwrap();
        let secret = dir.path().join("secret.json");
        fs::write(&secret, br#"{"0": "clip.mp3"}"#).unwrap();
        symlink(&secret, src.join("media")).unwrap();
        fs::write(src.join("0"), b"audio").unwrap();

        let out = dir.path().join("out.apkg");
        let err = zip_from_dir(&src, &out).unwrap_err();
        assert!(err.contains("symlinked media"), "{err}");
    }

    #[test]
    fn read_media_manifest_rejects_oversized_and_invalid_json() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("media");
        fs::write(&media, b"not valid json").unwrap();
        let err = read_media_manifest(&media, 1024).unwrap_err();
        assert!(err.contains("Invalid media manifest JSON"), "{err}");

        fs::write(&media, br#"{"0":"clip.mp3"}"#).unwrap();
        let oversize_err = read_media_manifest(&media, 4).unwrap_err();
        assert!(
            oversize_err.contains("exceeds max allowed size"),
            "{oversize_err}"
        );
    }

    #[test]
    fn zip_from_dir_writes_entries_in_deterministic_sorted_order_and_deflates_wav() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("z_last.txt"), b"z").unwrap();
        fs::write(src.join("a_first.txt"), b"a").unwrap();
        fs::write(src.join("m_sound.wav"), b"RIFF0000WAVE").unwrap();

        let out = dir.path().join("sorted.apkg");
        zip_from_dir(&src, &out).unwrap();

        let mut archive = zip::ZipArchive::new(fs::File::open(&out).unwrap()).unwrap();
        let mut names = Vec::new();
        for i in 0..archive.len() {
            let entry = archive.by_index(i).unwrap();
            let name = entry.name().unwrap().to_string();
            if name == "m_sound.wav" {
                assert_eq!(entry.compression(), zip::CompressionMethod::Deflated);
            }
            names.push(name);
        }
        assert_eq!(names, vec!["a_first.txt", "m_sound.wav", "z_last.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn zip_from_dir_skips_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let outside = dir.path().join("secret.txt");
        fs::create_dir(&src).unwrap();
        fs::write(&outside, b"secret").unwrap();
        fs::write(src.join("real.txt"), b"ok").unwrap();
        symlink(&outside, src.join("link.txt")).unwrap();
        let out = dir.path().join("out.apkg");
        zip_from_dir(&src, &out).unwrap();
        let mut archive = zip::ZipArchive::new(fs::File::open(&out).unwrap()).unwrap();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive.by_index(0).unwrap().name().unwrap(), "real.txt");
    }
}
