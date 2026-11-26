//! Display units of a text: an English (or other spaced-language) word, or one CJK character
//! (Japanese small kana and long marks ride on the mora before them). Subtitle lines, forced
//! alignment and word timing all cut text this way. Moved here from `vimmer-media`'s `align.rs`
//! (P1 step 11) so the pure subtitle code in [`crate::subtitles_auto`] can use it; `vimmer-media`
//! re-exports it unchanged.

/// Chinese, Japanese and Korean script characters. Each is its own unit, since these
/// languages do not separate words with spaces.
pub fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{309F}'   // Hiragana
        // Katakana, without ゠ (U+30A0) and the middle dot ・ (U+30FB), which are punctuation
        | '\u{30A1}'..='\u{30FA}'
        | '\u{30FC}'..='\u{30FF}'
        | '\u{31F0}'..='\u{31FF}' // Katakana phonetic extensions
        | '\u{3400}'..='\u{4DBF}' // CJK extension A
        | '\u{4E00}'..='\u{9FFF}' // CJK unified ideographs
        | '\u{F900}'..='\u{FAFF}' // CJK compatibility ideographs
        | '\u{AC00}'..='\u{D7AF}' // Hangul syllables
        | '\u{FF66}'..='\u{FF9F}' // Half-width katakana
        | '\u{20000}'..='\u{2FA1F}')
}

/// Small kana and the long-vowel mark belong to the mora before them, so they share its unit.
pub fn is_kana_modifier(c: char) -> bool {
    "ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶー々".contains(c)
}

/// Opening punctuation attaches to the unit after it instead of the one before.
pub fn is_opening(c: char) -> bool {
    "([{（［｛「『《〈【〔“‘\"'¿¡".contains(c)
}

/// Characters that take part in alignment. Everything else (spaces, punctuation) only rides along.
pub fn is_key_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Lowercased comparable characters of a string.
pub fn key_chars(s: &str) -> Vec<char> {
    s.chars()
        .filter(|&c| is_key_char(c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Splits a script into display units: an English (or other spaced-language) word, or a single
/// CJK character. Punctuation and whitespace are attached to a neighbouring unit, so the units
/// concatenate back to exactly `text`. Apostrophes and hyphens inside a word keep it whole
/// ("don't", "state-of-the-art"). Returns no units for text without letters or digits.
pub fn split_units(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut units: Vec<String> = Vec::new();
    // Text waiting to be prefixed to the next unit (leading punctuation, opening quotes).
    let mut pending = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if is_cjk(c) && !(is_kana_modifier(c) && !units.is_empty() && pending.is_empty()) {
            let mut unit = std::mem::take(&mut pending);
            unit.push(c);
            i += 1;
            while i < chars.len() && is_kana_modifier(chars[i]) {
                unit.push(chars[i]);
                i += 1;
            }
            units.push(unit);
        } else if is_cjk(c) {
            // A modifier directly after a finished unit (e.g. after a closing bracket).
            units.last_mut().expect("checked non-empty").push(c);
            i += 1;
        } else if is_key_char(c) {
            let mut unit = std::mem::take(&mut pending);
            while i < chars.len() {
                let d = chars[i];
                let joins = (d == '\'' || d == '’' || d == '-')
                    && i + 1 < chars.len()
                    && is_key_char(chars[i + 1])
                    && !is_cjk(chars[i + 1]);
                if (is_key_char(d) && !is_cjk(d)) || joins {
                    unit.push(d);
                    i += 1;
                } else {
                    break;
                }
            }
            units.push(unit);
        } else {
            // Whitespace or punctuation.
            // Straight quotes open only at the start or after a space; otherwise they close.
            let opens = is_opening(c)
                && (!matches!(c, '"' | '\'')
                    || i == 0
                    || chars[i - 1].is_whitespace()
                    || is_opening(chars[i - 1]));
            let attach_forward = units.is_empty() || opens || !pending.is_empty();
            if attach_forward {
                pending.push(c);
            } else {
                units.last_mut().expect("checked non-empty").push(c);
            }
            i += 1;
        }
    }
    if !pending.is_empty() {
        match units.last_mut() {
            Some(last) => last.push_str(&pending),
            None => return Vec::new(),
        }
    }
    units
}

