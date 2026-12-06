use std::borrow::Cow;
use std::collections::HashSet;

use crate::SubtitleLine;

fn is_unspaced_script(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0E01..=0x0E3A // Thai consonants & vowels
            | 0x0E40..=0x0E4E // Thai vowels & tone marks
            | 0x0E50..=0x0E59 // Thai digits
            | 0x1100..=0x11FF // Hangul Jamo
            | 0x3040..=0x309F // Hiragana
            | 0x30A0..=0x30FF // Katakana
            | 0x3130..=0x318F // Hangul Compatibility Jamo
            | 0x31F0..=0x31FF // Katakana Phonetic Extensions
            | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFF65..=0xFF9F // Halfwidth Katakana
            | 0x20000..=0x2FA1F // CJK Extensions B..F & Compat Supplement
    )
}

fn flush_latin(latin_buf: &mut String, words: &mut Vec<String>) {
    if latin_buf.chars().count() >= 2 {
        words.push(std::mem::take(latin_buf));
    } else {
        latin_buf.clear();
    }
}

fn flush_unspaced(unspaced_buf: &mut Vec<char>, words: &mut Vec<String>) {
    match unspaced_buf.len() {
        0 => {}
        1 => {
            words.push(unspaced_buf[0].to_string());
            unspaced_buf.clear();
        }
        _ => {
            for pair in unspaced_buf.windows(2) {
                let mut bigram = String::with_capacity(pair[0].len_utf8() + pair[1].len_utf8());
                bigram.push(pair[0]);
                bigram.push(pair[1]);
                words.push(bigram);
            }
            unspaced_buf.clear();
        }
    }
}

fn strip_balanced_delimiters(text: &str) -> String {
    let mut stripped = String::with_capacity(text.len());
    let mut stack: Vec<(char, usize)> = Vec::new();

    for ch in text.chars() {
        match ch {
            '<' | '[' | '(' => {
                stack.push((ch, stripped.len()));
                stripped.push(ch);
            }
            '>' | ']' | ')' => {
                let expected_open = match ch {
                    '>' => '<',
                    ']' => '[',
                    _ => '(',
                };
                if let Some(pos) = stack.iter().rposition(|&(open, _)| open == expected_open) {
                    let (_, start) = stack[pos];
                    stack.truncate(pos);
                    stripped.truncate(start);
                }
            }
            c => stripped.push(c),
        }
    }

    stripped
}

/// Strip markup, SDH sound effect tags, HTML tags, speaker prefixes and normalize contractions.
pub fn strip_markup_and_sdh(text: &str) -> String {
    // 1. Replace common HTML entities only when an entity prefix is present
    let unescaped: Cow<'_, str> = if text.contains('&') {
        Cow::Owned(
            text.replace("&nbsp;", " ")
                .replace("&amp;", "&")
                .replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&apos;", "'")
                .replace("&lt;", "<")
                .replace("&gt;", ">"),
        )
    } else {
        Cow::Borrowed(text)
    };

    // 2. Strip balanced bracketed / parenthetical / HTML content: <...>, [...], (...)
    let stripped = strip_balanced_delimiters(&unescaped);

    // 3. Normalize unicode apostrophes/quotes
    let normalized_quotes: String = stripped
        .chars()
        .map(|c| match c {
            '’' | '‘' | '`' | '´' => '\'',
            _ => c,
        })
        .collect();

    // 4. Tokenize and normalize contractions, alphanumeric words, and unspaced CJK/Thai runs
    let mut words = Vec::new();
    let mut latin_buf = String::new();
    let mut unspaced_buf = Vec::new();

    for raw_line in normalized_quotes.lines() {
        let mut line = raw_line.trim();

        // Strip leading speaker dashes or labels like "- Sue: " or "MAN: "
        if let Some(rest) = line.strip_prefix('-') {
            line = rest.trim_start();
        }
        if let Some(colon_pos) = line.find(':') {
            // If the text before colon is short and all uppercase or titlecase (e.g. "JOHN:", "Sue:"), strip it
            let prefix = &line[..colon_pos];
            if prefix.chars().count() < 25
                && prefix
                    .chars()
                    .all(|c| c.is_alphabetic() || c.is_whitespace())
            {
                line = line[colon_pos + 1..].trim_start();
            }
        }

        for raw_token in line.split_whitespace() {
            let lower = raw_token.to_lowercase();
            let token = normalize_contraction(&lower);

            for ch in token.chars() {
                if ch == '\'' {
                    continue;
                }
                if is_unspaced_script(ch) {
                    flush_latin(&mut latin_buf, &mut words);
                    unspaced_buf.push(ch);
                } else if ch.is_alphanumeric() {
                    flush_unspaced(&mut unspaced_buf, &mut words);
                    latin_buf.push(ch);
                } else {
                    flush_unspaced(&mut unspaced_buf, &mut words);
                }
            }

            flush_unspaced(&mut unspaced_buf, &mut words);
            flush_latin(&mut latin_buf, &mut words);
        }
    }

    words.join(" ")
}

fn normalize_contraction(token: &str) -> &str {
    match token.trim_matches(|c: char| !c.is_alphanumeric()) {
        "don't" | "dont" => "dont",
        "can't" | "cant" => "cant",
        "won't" | "wont" => "wont",
        "i'm" | "im" => "im",
        "it's" | "its" => "its",
        "you're" | "youre" => "youre",
        "we're" | "were" => "were",
        "they're" | "theyre" => "theyre",
        "i'll" | "ill" => "ill",
        "you'll" | "youll" => "youll",
        "he'll" | "hell" => "hell",
        "she'll" | "shell" => "shell",
        "we'll" | "well" => "well",
        "they'll" | "theyll" => "theyll",
        "i've" | "ive" => "ive",
        "you've" | "youve" => "youve",
        "we've" | "weve" => "weve",
        "they've" | "theyve" => "theyve",
        "i'd" | "id" => "id",
        "he'd" | "hed" => "hed",
        "she'd" | "shed" => "shed",
        "we'd" | "wed" => "wed",
        "they'd" | "theyd" => "theyd",
        "ain't" | "aint" => "aint",
        "let's" | "lets" => "lets",
        "who's" | "whos" => "whos",
        "what's" | "whats" => "whats",
        "where's" | "wheres" => "wheres",
        "there's" | "theres" => "theres",
        "that's" | "thats" => "thats",
        "didn't" | "didnt" => "didnt",
        "doesn't" | "doesnt" => "doesnt",
        "haven't" | "havent" => "havent",
        "hasn't" | "hasnt" => "hasnt",
        "wouldn't" | "wouldnt" => "wouldnt",
        "couldn't" | "couldnt" => "couldnt",
        "shouldn't" | "shouldnt" => "shouldnt",
        other => other,
    }
}

#[derive(Debug, Clone)]
pub struct CleanText {
    pub raw: String,
    pub clean: String,
    pub tokens: Vec<String>,
    pub token_set: HashSet<String>,
    chars: Vec<char>,
    token_counts: Vec<(String, usize)>,
}

impl CleanText {
    pub fn new(text: &str) -> Self {
        let clean = strip_markup_and_sdh(text);
        let chars: Vec<char> = clean.chars().collect();
        let tokens: Vec<String> = clean.split_whitespace().map(String::from).collect();
        let token_set: HashSet<String> = tokens.iter().cloned().collect();
        let mut token_counts: Vec<(String, usize)> = Vec::with_capacity(tokens.len());
        if !tokens.is_empty() {
            let mut sorted = tokens.clone();
            sorted.sort_unstable();
            for tok in sorted {
                if let Some(last) = token_counts.last_mut()
                    && last.0 == tok
                {
                    last.1 += 1;
                } else {
                    token_counts.push((tok, 1));
                }
            }
        }
        Self {
            raw: text.to_string(),
            clean,
            tokens,
            token_set,
            chars,
            token_counts,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    fn multiset_overlap(&self, other: &Self) -> usize {
        let mut i = 0;
        let mut j = 0;
        let mut overlap = 0;
        let left = &self.token_counts;
        let right = &other.token_counts;
        while i < left.len() && j < right.len() {
            match left[i].0.cmp(&right[j].0) {
                std::cmp::Ordering::Less => i += 1,
                std::cmp::Ordering::Greater => j += 1,
                std::cmp::Ordering::Equal => {
                    overlap += left[i].1.min(right[j].1);
                    i += 1;
                    j += 1;
                }
            }
        }
        overlap
    }

    fn token_f1_from_overlap(&self, other: &Self, overlap: usize) -> f64 {
        if overlap == 0 || self.tokens.is_empty() || other.tokens.is_empty() {
            return 0.0;
        }
        let overlap_f = overlap as f64;
        let prec = overlap_f / other.tokens.len() as f64;
        let rec = overlap_f / self.tokens.len() as f64;
        ((2.0 * prec * rec) / (prec + rec)).min(1.0)
    }

    fn token_containment_from_overlap(&self, other: &Self, overlap: usize) -> f64 {
        if overlap == 0 || self.tokens.is_empty() || other.tokens.is_empty() {
            return 0.0;
        }
        let min_len = self.tokens.len().min(other.tokens.len()) as f64;
        (overlap as f64 / min_len).min(1.0)
    }

    /// F1 harmonic mean between token precision and recall using multiset intersection.
    pub fn token_f1(&self, other: &Self) -> f64 {
        if self.tokens.is_empty() || other.tokens.is_empty() {
            return 0.0;
        }
        let overlap = self.multiset_overlap(other);
        self.token_f1_from_overlap(other, overlap)
    }

    /// Token containment: multiset overlap divided by min(len1, len2).
    /// Highly effective when a transcribed segment is a sub-phrase or covers multiple lines.
    pub fn token_containment(&self, other: &Self) -> f64 {
        if self.tokens.is_empty() || other.tokens.is_empty() {
            return 0.0;
        }
        let overlap = self.multiset_overlap(other);
        self.token_containment_from_overlap(other, overlap)
    }

    /// Combined similarity blending F1, containment, and character edit similarity
    pub fn similarity(&self, other: &Self) -> f64 {
        self.similarity_with_threshold(other, 0.0)
    }

    pub(crate) fn similarity_with_threshold(&self, other: &Self, min_threshold: f64) -> f64 {
        let overlap = if self.tokens.is_empty() || other.tokens.is_empty() {
            0
        } else {
            self.multiset_overlap(other)
        };
        let f1 = self.token_f1_from_overlap(other, overlap);
        let token_score = if f1 == 0.0 {
            0.0
        } else {
            let containment = self.token_containment_from_overlap(other, overlap);
            // If high containment, blend it with F1 to reward matching sub-phrases
            if containment > 0.8 && f1 > 0.35 {
                (f1 * 0.6) + (containment * 0.4)
            } else {
                f1
            }
        };

        if (token_score * 0.75) + 0.25 < min_threshold {
            return token_score * 0.75;
        }

        let char_score = char_similarity(&self.chars, &other.chars);
        (token_score * 0.75) + (char_score * 0.25)
    }
}

fn char_similarity(left: &[char], right: &[char]) -> f64 {
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let max_len = left.len().max(right.len()) as f64;
    let dist = levenshtein(left, right) as f64;
    (1.0 - (dist / max_len)).max(0.0)
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a == b {
        return 0;
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if short.len() < 128 {
        let width = short.len() + 1;
        let mut prev = [0usize; 128];
        let mut curr = [0usize; 128];
        for (j, slot) in prev[..width].iter_mut().enumerate() {
            *slot = j;
        }
        for (i, &ch_long) in long.iter().enumerate() {
            curr[0] = i + 1;
            for (j, &ch_short) in short.iter().enumerate() {
                let cost = usize::from(ch_long != ch_short);
                curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
            }
            prev[..width].copy_from_slice(&curr[..width]);
        }
        return prev[short.len()];
    }

    let mut prev: Vec<usize> = (0..=short.len()).collect();
    let mut curr = vec![0usize; short.len() + 1];

    for (i, &ch_long) in long.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &ch_short) in short.iter().enumerate() {
            let cost = usize::from(ch_long != ch_short);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        prev.copy_from_slice(&curr);
    }
    prev[short.len()]
}

/// Detect language from subtitle text heuristics (scripts and distinctive stop words).
pub fn detect_subtitle_language(subtitles: &[SubtitleLine]) -> Option<String> {
    if subtitles.is_empty() {
        return None;
    }

    let mut sample_text = String::with_capacity(8192);
    let sample_limit = subtitles.len().min(80);
    for sub in subtitles.iter().take(sample_limit) {
        sample_text.push(' ');
        sample_text.push_str(&sub.text);
    }

    // 1. Script checks
    let mut japanese_chars = 0usize;
    let mut chinese_chars = 0usize;
    let mut korean_chars = 0usize;
    let mut cyrillic_chars = 0usize;
    let mut arabic_chars = 0usize;
    let mut greek_chars = 0usize;
    let mut hebrew_chars = 0usize;
    let mut thai_chars = 0usize;

    for ch in sample_text.chars() {
        match ch as u32 {
            0x3040..=0x30FF => japanese_chars += 1,
            0x4E00..=0x9FFF => chinese_chars += 1,
            0xAC00..=0xD7AF | 0x1100..=0x11FF => korean_chars += 1,
            0x0400..=0x04FF => cyrillic_chars += 1,
            0x0600..=0x06FF => arabic_chars += 1,
            0x0370..=0x03FF => greek_chars += 1,
            0x0590..=0x05FF => hebrew_chars += 1,
            0x0E00..=0x0E7F => thai_chars += 1,
            _ => {}
        }
    }

    if japanese_chars >= 5 {
        return Some("ja".into());
    }
    if chinese_chars >= 10 {
        return Some("zh".into());
    }
    if korean_chars >= 5 {
        return Some("ko".into());
    }
    if cyrillic_chars >= 10 {
        return Some("ru".into());
    }
    if arabic_chars >= 10 {
        return Some("ar".into());
    }
    if greek_chars >= 10 {
        return Some("el".into());
    }
    if hebrew_chars >= 10 {
        return Some("he".into());
    }
    if thai_chars >= 10 {
        return Some("th".into());
    }

    // 2. Latin stop word frequencies
    let clean_sample = strip_markup_and_sdh(&sample_text);
    let words: Vec<&str> = clean_sample.split_whitespace().collect();

    let english_markers = [
        "the", "and", "you", "that", "was", "for", "with", "have", "this", "what", "are", "from",
        "not", "here", "they", "there", "about",
    ];
    let italian_markers = [
        "che", "non", "sono", "una", "per", "con", "questo", "della", "delle", "dello", "tutto",
        "anche", "cosa", "bene", "perche", "grazie",
    ];
    let spanish_markers = [
        "que", "para", "como", "este", "pero", "bien", "todo", "esta", "estoy", "nada", "tiene",
        "gracias", "entonces", "cuando", "donde",
    ];
    let french_markers = [
        "dans", "avec", "pour", "cette", "mais", "tout", "faire", "nous", "vous", "elle", "sont",
        "comme", "bien", "merci",
    ];
    let german_markers = [
        "nicht", "eine", "oder", "auch", "wenn", "nach", "haben", "dieser", "einem", "einer",
        "danke", "immer", "jetzt",
    ];
    let portuguese_markers = [
        "para", "como", "mais", "isso", "esse", "esta", "muito", "estou", "quando", "obrigado",
        "voce", "mesmo",
    ];

    let mut scores = [
        ("en", count_matches(&words, &english_markers)),
        ("it", count_matches(&words, &italian_markers)),
        ("es", count_matches(&words, &spanish_markers)),
        ("fr", count_matches(&words, &french_markers)),
        ("de", count_matches(&words, &german_markers)),
        ("pt", count_matches(&words, &portuguese_markers)),
    ];

    scores.sort_by_key(|a| std::cmp::Reverse(a.1));

    if scores[0].1 >= 4 && scores[0].1 > scores[1].1 {
        Some(scores[0].0.to_string())
    } else {
        None
    }
}

fn count_matches(words: &[&str], markers: &[&str]) -> usize {
    words.iter().filter(|w| markers.contains(w)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strip_markup_and_sdh() {
        let input = "<i>[Radio playing]</i><br>- Sue: Well, here we are. I turn down here at the next block.";
        let cleaned = strip_markup_and_sdh(input);
        assert_eq!(cleaned, "well here we are turn down here at the next block");
    }

    #[test]
    fn test_contraction_normalization() {
        let input = "I don't know, it's not what I'll do, but we're ready.";
        let cleaned = strip_markup_and_sdh(input);
        assert_eq!(cleaned, "dont know its not what ill do but were ready");
    }

    #[test]
    fn test_detect_subtitle_language() {
        let en_subs = vec![
            SubtitleLine {
                id: 1,
                start_ms: 1000,
                text: "Well, here we are. I turn down here at the next block.".into(),
            },
            SubtitleLine {
                id: 2,
                start_ms: 4000,
                text: "Thanks, mister. I'll get off there and see what is with that.".into(),
            },
        ];
        assert_eq!(detect_subtitle_language(&en_subs), Some("en".into()));

        let it_subs = vec![
            SubtitleLine {
                id: 1,
                start_ms: 1000,
                text: "Beh, eccoci qui. Svolta qui alla prossima fermata.".into(),
            },
            SubtitleLine {
                id: 2,
                start_ms: 4000,
                text: "Grazie, signore. Scendo lì che non sono per niente stanco.".into(),
            },
        ];
        assert_eq!(detect_subtitle_language(&it_subs), Some("it".into()));
    }

    #[test]
    fn test_similarity_containment() {
        let whisper = CleanText::new("I turned down here at the next block");
        let sub = CleanText::new(
            "Well, here we are. I turn down here at the next block. Thanks, mister.",
        );
        let sim = whisper.similarity(&sub);
        assert!(
            sim > 0.55,
            "Expected high similarity for subphrase, got {sim}"
        );

        let unrelated = CleanText::new("completely unrelated banana helicopter");
        assert!(unrelated.similarity_with_threshold(&sub, 0.40) < 0.40);
        assert_eq!(whisper.similarity_with_threshold(&sub, 0.0), sim);
    }

    #[test]
    fn repeated_words_never_exceed_unit_f1_or_containment() {
        let repeated = CleanText::new("no no no no");
        let single = CleanText::new("no");
        let f1 = repeated.token_f1(&single);
        let cont = repeated.token_containment(&single);
        let sim = repeated.similarity(&single);
        assert!((0.0..=1.0).contains(&f1), "token_f1 out of bounds: {f1}");
        assert!(
            (0.0..=1.0).contains(&cont),
            "token_containment out of bounds: {cont}"
        );
        assert!(
            (0.0..=1.0).contains(&sim),
            "similarity out of bounds: {sim}"
        );
        assert!((f1 - 0.4).abs() < 1e-9);
        assert!((cont - 1.0).abs() < 1e-9);
        assert_eq!(repeated.token_f1(&single), single.token_f1(&repeated));

        let asym_a = CleanText::new("yes yes yes no");
        let asym_b = CleanText::new("yes no");
        assert!(asym_a.token_f1(&asym_b) <= 1.0);
        assert!(asym_a.token_containment(&asym_b) <= 1.0);
    }

    #[test]
    fn unclosed_delimiters_do_not_drop_trailing_text_and_entities_work() {
        assert_eq!(
            strip_markup_and_sdh("x < 5 and value is 10"),
            "and value is 10"
        );
        assert_eq!(
            strip_markup_and_sdh("He walked away (laughs"),
            "he walked away laughs"
        );
        assert_eq!(
            strip_markup_and_sdh("Wait [music starts"),
            "wait music starts"
        );
        assert_eq!(
            strip_markup_and_sdh("<i>[Music]</i> Hello (sigh) &amp; goodbye"),
            "hello goodbye"
        );
        // Single Latin/accented char is dropped by char count, not byte length
        assert!(CleanText::new("é").is_empty());
        assert!(CleanText::new("a").is_empty());
    }

    #[test]
    fn spaceless_cjk_and_thai_sentences_produce_bigrams_and_match() {
        let ja_whisper = CleanText::new("今日はいい天気ですね");
        let ja_srt = CleanText::new("<i>[音楽]</i>今日はいい天気ですね。");
        assert!(ja_whisper.tokens.len() >= 2);
        assert!(ja_srt.tokens.len() >= 2);
        assert!(ja_whisper.similarity(&ja_srt) > 0.9);

        let zh_whisper = CleanText::new("我们今天去公园玩");
        let zh_srt = CleanText::new("我们今天去公园");
        assert!(zh_whisper.tokens.len() >= 2);
        assert!(zh_srt.tokens.len() >= 2);
        assert!(zh_whisper.similarity(&zh_srt) > 0.7);

        let th_whisper = CleanText::new("วันนี้อากาศดีมากเลย");
        let th_srt = CleanText::new("วันนี้อากาศดีมาก");
        assert!(th_whisper.tokens.len() >= 2);
        assert!(th_srt.tokens.len() >= 2);
        assert!(th_whisper.similarity(&th_srt) > 0.7);

        // Single CJK character is preserved as a single-char token
        assert_eq!(CleanText::new("私").tokens, vec!["私".to_string()]);
    }
}
