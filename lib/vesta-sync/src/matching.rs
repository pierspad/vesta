use std::path::{Path, PathBuf};

pub fn suggest_media_for_srt(srt_path: &Path) -> std::io::Result<Option<PathBuf>> {
    let Some(parent) = srt_path.parent() else {
        return Ok(None);
    };
    let Some(srt_stem) = srt_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    else {
        return Ok(None);
    };

    let srt_tokens = normalized_tokens(srt_stem);
    let srt_ep = extract_episode_number(srt_stem);
    let srt_joined = srt_tokens.join(" ");
    let srt_stem_simplified = simplify_subtitle_stem(srt_stem);

    let mut candidates: Vec<(PathBuf, i32)> = Vec::new();
    for entry in std::fs::read_dir(parent)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if !path.is_file() || !is_media_path(&path) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let media_tokens = normalized_tokens(stem);
        if media_tokens.is_empty() {
            continue;
        }

        let mut score: i32 = 0;
        if stem.eq_ignore_ascii_case(srt_stem) {
            score += 100;
        }

        let media_stem_simplified = simplify_subtitle_stem(stem);
        if !srt_stem_simplified.is_empty()
            && media_stem_simplified.eq_ignore_ascii_case(&srt_stem_simplified)
        {
            score += 80;
        }

        let media_joined = media_tokens.join(" ");
        if !srt_joined.is_empty()
            && !media_joined.is_empty()
            && (media_joined.contains(&srt_joined) || srt_joined.contains(&media_joined))
        {
            score += 40;
        }

        score += token_overlap_score(&srt_tokens, &media_tokens);

        match (srt_ep, extract_episode_number(stem)) {
            (Some(a), Some(b)) if a == b => score += 35,
            (Some(_), Some(_)) => score -= 20,
            _ => {}
        }

        candidates.push((path, score));
    }

    Ok(best_confident(candidates, 12))
}

pub fn suggest_companion_subtitle_for_srt(srt_path: &Path) -> std::io::Result<Option<PathBuf>> {
    let Some(parent) = srt_path.parent() else {
        return Ok(None);
    };
    let Some(srt_stem) = srt_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    else {
        return Ok(None);
    };

    let source_tokens = normalized_tokens(srt_stem);
    let source_joined = source_tokens.join(" ");
    let source_ep = extract_episode_number(srt_stem);
    let source_lang = extract_lang_code(srt_stem);
    let source_role = extract_subtitle_role(srt_stem);
    let source_stem_simplified = simplify_subtitle_stem(srt_stem);

    let mut candidates: Vec<(PathBuf, i32)> = Vec::new();
    for entry in std::fs::read_dir(parent)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if !path.is_file() || !is_subtitle_path(&path) || path == srt_path {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let candidate_tokens = normalized_tokens(stem);
        if candidate_tokens.is_empty() {
            continue;
        }
        let candidate_joined = candidate_tokens.join(" ");

        let mut score: i32 = 0;
        if stem.eq_ignore_ascii_case(srt_stem) {
            score += 90;
        }

        let candidate_stem_simplified = simplify_subtitle_stem(stem);
        if !source_stem_simplified.is_empty()
            && source_stem_simplified.eq_ignore_ascii_case(&candidate_stem_simplified)
        {
            score += 80;
        }
        if !source_joined.is_empty()
            && !candidate_joined.is_empty()
            && (candidate_joined.contains(&source_joined)
                || source_joined.contains(&candidate_joined))
        {
            score += 35;
        }

        score += token_overlap_score(&source_tokens, &candidate_tokens);

        match (source_ep, extract_episode_number(stem)) {
            (Some(a), Some(b)) if a == b => score += 30,
            (Some(_), Some(_)) => score -= 20,
            _ => {}
        }

        match (source_lang.as_deref(), extract_lang_code(stem).as_deref()) {
            (Some(a), Some(b)) if a != b => score += 22,
            (Some(a), Some(b)) if a == b => score -= 12,
            _ => {}
        }

        match (source_role, extract_subtitle_role(stem)) {
            (Some("original"), Some("reference")) | (Some("reference"), Some("original")) => {
                score += 25
            }
            (Some(a), Some(b)) if a == b => score -= 8,
            _ => {}
        }

        candidates.push((path, score));
    }

    Ok(best_confident(candidates, 10))
}

fn best_confident(mut candidates: Vec<(PathBuf, i32)>, lead: i32) -> Option<PathBuf> {
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|c| std::cmp::Reverse(c.1));

    let (best_path, best_score) = &candidates[0];
    let confident = match candidates.get(1) {
        Some((_, second)) => {
            *best_score >= 45 && (*best_score >= second.saturating_add(lead) || *second < 40)
        }
        None => *best_score >= 45,
    };
    confident.then(|| best_path.clone())
}

fn is_media_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    matches!(
        ext.as_str(),
        "mp4"
            | "mkv"
            | "avi"
            | "webm"
            | "mov"
            | "m4v"
            | "m2ts"
            | "mpeg"
            | "mpg"
            | "mp3"
            | "wav"
            | "ogg"
            | "flac"
            | "m4a"
            | "aac"
            | "wma"
            | "opus"
            | "m4b"
    )
}

fn is_subtitle_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    matches!(ext.as_str(), "srt" | "ass" | "ssa" | "vtt")
}

fn normalized_tokens(name: &str) -> Vec<String> {
    const STOPWORDS: &[&str] = &[
        "1080p",
        "2160p",
        "480p",
        "720p",
        "aac",
        "bluray",
        "brrip",
        "de",
        "dvdrip",
        "en",
        "eng",
        "es",
        "fr",
        "fra",
        "ger",
        "h264",
        "h265",
        "hevc",
        "it",
        "ita",
        "ja",
        "jpn",
        "ru",
        "rus",
        "spa",
        "srt",
        "sub",
        "subs",
        "subtitle",
        "subtitles",
        "v2",
        "v3",
        "webrip",
        "x264",
        "x265",
    ];

    let mut token = String::new();
    let mut tokens = Vec::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            token.push(ch.to_ascii_lowercase());
        } else if !token.is_empty() {
            tokens.push(std::mem::take(&mut token));
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }

    tokens
        .into_iter()
        .filter(|t| STOPWORDS.binary_search(&t.as_str()).is_err())
        .collect()
}

fn token_overlap_score(a: &[String], b: &[String]) -> i32 {
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let common = if a.len() <= 6 && b.len() <= 6 {
        a.iter().filter(|t| b.iter().any(|bt| bt == *t)).count() as i32
    } else {
        let b_set: std::collections::HashSet<&str> = b.iter().map(String::as_str).collect();
        a.iter().filter(|t| b_set.contains(t.as_str())).count() as i32
    };
    let denom = a.len().max(b.len()) as i32;
    (common * 50) / denom
}

fn extract_episode_number(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    let bytes = lower.as_bytes();

    for i in 0..bytes.len() {
        if bytes[i] == b's' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'e' {
                let start = j + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end > start
                    && let Ok(v) = lower[start..end].parse::<u32>()
                {
                    return Some(v);
                }
            }
        }
    }

    for part in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
        if (1..=3).contains(&part.len())
            && part.chars().all(|c| c.is_ascii_digit())
            && let Ok(v) = part.parse::<u32>()
        {
            return Some(v);
        }
    }

    None
}

fn extract_lang_code(name: &str) -> Option<String> {
    const LANG_CODES: &[&str] = &[
        "it", "ita", "en", "eng", "ja", "jpn", "es", "spa", "fr", "fra", "de", "ger", "ru", "rus",
        "pt", "por", "zh", "zho", "ko", "kor",
    ];

    let lower = name.to_ascii_lowercase();
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|token| LANG_CODES.contains(token))
        .map(str::to_string)
}

fn extract_subtitle_role(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if ["native", "original", "orig", "source"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some("original");
    }
    if [
        "translated",
        "translation",
        "tradotto",
        "traduzione",
        "reference",
        "ref",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return Some("reference");
    }
    None
}

/// Reduces a filename stem to lowercase alphanumeric tokens stripped of release years
/// and role/language markers so companion subtitle files collapse to the same stem.
fn simplify_subtitle_stem(name: &str) -> String {
    const NOISE: &[&str] = &[
        "de",
        "en",
        "eng",
        "es",
        "fr",
        "fra",
        "ger",
        "it",
        "ita",
        "ja",
        "jpn",
        "native",
        "orig",
        "original",
        "ref",
        "reference",
        "ru",
        "rus",
        "source",
        "spa",
        "srt",
        "sub",
        "subs",
        "subtitle",
        "subtitles",
        "tradotto",
        "traduzione",
        "translated",
        "translation",
    ];

    let mut result = String::with_capacity(name.len());
    for token in name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
    {
        let lower = token.to_ascii_lowercase();
        let is_year = lower.len() == 4
            && lower.chars().all(|c| c.is_ascii_digit())
            && lower
                .parse::<u32>()
                .is_ok_and(|yr| (1900..=2099).contains(&yr));

        if !is_year && NOISE.binary_search(&lower.as_str()).is_err() {
            if !result.is_empty() {
                result.push(' ');
            }
            result.push_str(&lower);
        }
    }
    result
}

/// Suggests subtitle files in the same directory that match `media_path`,
/// sorted by descending confidence score.
pub fn suggest_subtitles_for_media(media_path: &Path) -> std::io::Result<Vec<(PathBuf, i32)>> {
    let Some(parent) = media_path.parent() else {
        return Ok(Vec::new());
    };
    let Some(media_stem) = media_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    else {
        return Ok(Vec::new());
    };

    let media_tokens = normalized_tokens(media_stem);
    let media_ep = extract_episode_number(media_stem);
    let media_joined = media_tokens.join(" ");
    let media_stem_simplified = simplify_subtitle_stem(media_stem);

    let mut candidates: Vec<(PathBuf, i32)> = Vec::new();
    for entry in std::fs::read_dir(parent)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if !path.is_file() || !is_subtitle_path(&path) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let srt_tokens = normalized_tokens(stem);
        if srt_tokens.is_empty() {
            continue;
        }
        let srt_joined = srt_tokens.join(" ");

        let mut score: i32 = 0;
        if stem.eq_ignore_ascii_case(media_stem) {
            score += 100;
        }

        let srt_stem_simplified = simplify_subtitle_stem(stem);
        if !srt_stem_simplified.is_empty()
            && srt_stem_simplified.eq_ignore_ascii_case(&media_stem_simplified)
        {
            score += 80;
        }

        if !media_joined.is_empty()
            && !srt_joined.is_empty()
            && (srt_joined.contains(&media_joined) || media_joined.contains(&srt_joined))
        {
            score += 40;
        }

        score += token_overlap_score(&media_tokens, &srt_tokens);

        match (media_ep, extract_episode_number(stem)) {
            (Some(a), Some(b)) if a == b => score += 35,
            (Some(_), Some(_)) => score -= 20,
            _ => {}
        }

        candidates.push((path, score));
    }

    candidates.sort_unstable_by_key(|c| std::cmp::Reverse(c.1));

    Ok(candidates)
}

/// Assigns `target` (to retime/review) and `native` (reference) roles from a ranked
/// list of candidate subtitle files — typically the output of [`suggest_subtitles_for_media`].
pub fn suggest_target_native_subtitles(
    candidates: &[(PathBuf, i32)],
    default_target_lang: Option<&str>,
    default_native_lang: Option<&str>,
) -> (Option<PathBuf>, Option<PathBuf>) {
    if candidates.is_empty() {
        return (None, None);
    }

    let mut target: Option<PathBuf> = None;
    let mut native: Option<PathBuf> = None;

    const REFERENCE_KEYWORDS: &[&str] = &[
        "translated",
        "translation",
        "tradotto",
        "traduzione",
        "reference",
        "ref",
    ];
    const ORIGINAL_KEYWORDS: &[&str] = &["native", "original", "orig", "source"];

    for (path, _) in candidates {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower_stem = stem.to_lowercase();
        let is_ref = REFERENCE_KEYWORDS.iter().any(|k| lower_stem.contains(k));
        let is_orig = ORIGINAL_KEYWORDS.iter().any(|k| lower_stem.contains(k));

        if is_ref && target.is_none() {
            target = Some(path.clone());
        } else if is_orig && native.is_none() {
            native = Some(path.clone());
        }
    }

    let matches_lang = |path: &Path, lang: Option<&str>| -> bool {
        let Some(lang) = lang.map(str::trim).filter(|l| !l.is_empty()) else {
            return false;
        };
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            return false;
        };
        let lower_lang = lang.to_lowercase();
        stem.split(|c: char| !c.is_alphanumeric())
            .filter(|token| !token.is_empty())
            .any(|token| token.to_lowercase() == lower_lang)
            || stem
                .split(['.', '_', '[', ']', ' ', '(', ')'])
                .filter(|token| !token.is_empty())
                .any(|token| token.eq_ignore_ascii_case(&lower_lang))
    };
    for (path, _) in candidates {
        if target.is_some() && native.is_some() {
            break;
        }
        if Some(path) == target.as_ref() || Some(path) == native.as_ref() {
            continue;
        }
        if target.is_none() && matches_lang(path, default_target_lang) {
            target = Some(path.clone());
        } else if native.is_none() && matches_lang(path, default_native_lang) {
            native = Some(path.clone());
        }
    }

    if target.is_none() {
        target = candidates
            .iter()
            .map(|(p, _)| p)
            .find(|p| Some(*p) != native.as_ref())
            .cloned();
    }
    if native.is_none() {
        native = candidates
            .iter()
            .map(|(p, _)| p)
            .find(|p| Some(*p) != target.as_ref())
            .cloned();
    }

    (target, native)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_episode_number() {
        assert_eq!(extract_episode_number("Show.S01E04.1080p"), Some(4));

        assert_eq!(extract_episode_number("Anime - 07 [1080p]"), Some(7));

        assert_eq!(extract_episode_number("Detour_parte2"), None);
        assert_eq!(extract_episode_number("NoNumbersHere"), None);
    }

    #[test]
    fn detects_media_and_subtitle_extensions() {
        assert!(is_media_path(Path::new("a/b/movie.mkv")));
        assert!(is_media_path(Path::new("song.MP3")));
        assert!(!is_media_path(Path::new("notes.txt")));
        assert!(is_subtitle_path(Path::new("x.srt")));
        assert!(!is_subtitle_path(Path::new("x.mkv")));
    }

    #[test]
    fn token_overlap_is_normalised_to_longest_set() {
        let a = vec!["detour".to_string(), "parte1".to_string()];
        let b = vec!["detour".to_string(), "parte1".to_string()];
        assert_eq!(token_overlap_score(&a, &b), 50);
        assert_eq!(token_overlap_score(&a, &[]), 0);
    }

    #[test]
    fn lang_and_role_extraction() {
        assert_eq!(extract_lang_code("Movie.ita.srt").as_deref(), Some("ita"));
        assert_eq!(extract_lang_code("Movie.srt"), None);
        assert_eq!(extract_subtitle_role("Movie.original"), Some("original"));
        assert_eq!(extract_subtitle_role("Movie.translated"), Some("reference"));
        assert_eq!(extract_subtitle_role("Movie"), None);
    }

    #[test]
    fn simplify_strips_role_and_lang_markers() {
        assert_eq!(
            simplify_subtitle_stem("Detour-en-original"),
            simplify_subtitle_stem("Detour.ita.translated")
        );
    }

    #[test]
    fn simplify_strips_release_year() {
        assert_eq!(
            simplify_subtitle_stem("Detour (1945)"),
            simplify_subtitle_stem("Detour-en")
        );
        assert_eq!(simplify_subtitle_stem("Detour.1945"), "detour");
    }

    #[test]
    fn suggest_target_native_handles_no_candidates() {
        assert_eq!(
            suggest_target_native_subtitles(&[], Some("en"), Some("it")),
            (None, None)
        );
    }

    #[test]
    fn suggest_target_native_single_candidate_becomes_target() {
        let candidates = vec![(PathBuf::from("Movie.srt"), 60)];
        assert_eq!(
            suggest_target_native_subtitles(&candidates, None, None),
            (Some(PathBuf::from("Movie.srt")), None)
        );
    }

    #[test]
    fn suggest_target_native_explicit_roles_in_filename() {
        let candidates = vec![
            (PathBuf::from("Movie.translated.srt"), 60),
            (PathBuf::from("Movie.original.srt"), 55),
        ];
        assert_eq!(
            suggest_target_native_subtitles(&candidates, None, None),
            (
                Some(PathBuf::from("Movie.translated.srt")),
                Some(PathBuf::from("Movie.original.srt"))
            )
        );
    }

    #[test]
    fn suggest_target_native_falls_back_positionally_without_roles() {
        let candidates = vec![
            (PathBuf::from("Show.en.srt"), 60),
            (PathBuf::from("Show.it.srt"), 50),
        ];
        assert_eq!(
            suggest_target_native_subtitles(&candidates, None, None),
            (
                Some(PathBuf::from("Show.en.srt")),
                Some(PathBuf::from("Show.it.srt"))
            )
        );
    }

    #[test]
    fn suggest_target_native_matches_default_languages() {
        let candidates = vec![
            (PathBuf::from("Show.it.srt"), 60),
            (PathBuf::from("Show.en.srt"), 55),
        ];
        assert_eq!(
            suggest_target_native_subtitles(&candidates, Some("en"), Some("it")),
            (
                Some(PathBuf::from("Show.en.srt")),
                Some(PathBuf::from("Show.it.srt"))
            )
        );
    }

    #[test]
    fn best_confident_requires_clear_lead() {
        let c = vec![(PathBuf::from("a"), 60), (PathBuf::from("b"), 20)];
        assert_eq!(best_confident(c, 12), Some(PathBuf::from("a")));

        let c = vec![(PathBuf::from("a"), 30)];
        assert_eq!(best_confident(c, 12), None);

        let c = vec![(PathBuf::from("a"), 50), (PathBuf::from("b"), 46)];
        assert_eq!(best_confident(c, 12), None);
    }

    #[test]
    fn suggest_media_for_srt_matches_release_year_and_ignores_clips() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("Detour-en.srt");
        let film = dir.path().join("Detour(1945).mp4");
        let clip = dir.path().join("Detour_Hardcoded_Subs_Clip.mp4");
        std::fs::write(&srt, b"").unwrap();
        std::fs::write(&film, b"").unwrap();
        std::fs::write(&clip, b"").unwrap();

        assert_eq!(suggest_media_for_srt(&srt).unwrap(), Some(film));
    }

    #[test]
    fn suggest_media_for_srt_disambiguates_movies_by_year_token() {
        let dir = tempfile::tempdir().unwrap();
        let srt = dir.path().join("Blade Runner 2049-en.srt");
        let sequel = dir.path().join("Blade Runner 2049.mp4");
        let original = dir.path().join("Blade Runner (1982).mp4");
        std::fs::write(&srt, b"").unwrap();
        std::fs::write(&sequel, b"").unwrap();
        std::fs::write(&original, b"").unwrap();

        assert_eq!(suggest_media_for_srt(&srt).unwrap(), Some(sequel));
    }

    #[test]
    fn suggest_target_native_matches_whole_language_tokens_only() {
        let candidates = vec![
            (PathBuf::from("Spirited.en.srt"), 80),
            (PathBuf::from("Movie.it.srt"), 60),
        ];
        // "it" must not match substring "it" inside "Spirited"
        assert_eq!(
            suggest_target_native_subtitles(&candidates, Some("en"), Some("it")),
            (
                Some(PathBuf::from("Spirited.en.srt")),
                Some(PathBuf::from("Movie.it.srt"))
            )
        );

        let reversed = vec![
            (PathBuf::from("Spirited.en.srt"), 80),
            (PathBuf::from("French.srt"), 70),
        ];
        // "en" must not match substring "en" inside "French", and "it" must not match "Spirited"
        let (target, native) = suggest_target_native_subtitles(&reversed, Some("it"), Some("en"));
        assert_eq!(target, Some(PathBuf::from("French.srt")));
        assert_eq!(native, Some(PathBuf::from("Spirited.en.srt")));

        let bracketed = vec![
            (PathBuf::from("Show [it].srt"), 80),
            (PathBuf::from("Show-en_v2.srt"), 70),
        ];
        assert_eq!(
            suggest_target_native_subtitles(&bracketed, Some("en"), Some("it")),
            (
                Some(PathBuf::from("Show-en_v2.srt")),
                Some(PathBuf::from("Show [it].srt"))
            )
        );
    }
}
