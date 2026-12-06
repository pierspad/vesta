# vesta-apkg

Low-level helpers for reading and writing Anki `.apkg` ZIP archives (`unzip_to`, `extract_file_from_zip`, `zip_from_dir`).

This crate is used by `vesta-refine` when modifying existing packages. It contains archive-level operations (storing recognized media files uncompressed and deflating database/manifest entries); card and SQLite deck generation belong in `vesta-flashcards`, which uses its own streaming ZIP writer.

```bash
cargo test -p vesta-apkg
```

See [`docs/modules/vesta-apkg.md`](../../docs/modules/vesta-apkg.md) for API signatures and examples. License: GPL-3.0-only.
