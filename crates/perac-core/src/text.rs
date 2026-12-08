use std::collections::BTreeSet;

use crate::PeracError;

const STOP_WORDS: &[&str] = &[
    "about", "after", "again", "against", "all", "also", "and", "any", "are", "been", "before",
    "being", "between", "but", "can", "could", "did", "does", "doing", "each", "every", "for",
    "from", "get", "gets", "got", "has", "have", "how", "into", "its", "just", "like", "made",
    "make", "makes", "may", "might", "more", "most", "must", "need", "needs", "new", "not", "one",
    "only", "onto", "other", "our", "out", "over", "per", "should", "some", "such", "task",
    "tasks", "than", "that", "the", "their", "them", "then", "these", "they", "thing", "things",
    "this", "those", "through", "too", "two", "under", "use", "used", "uses", "using", "very",
    "via", "want", "wants", "was", "were", "what", "when", "whenever", "where", "which", "while",
    "who", "whom", "why", "will", "with", "within", "without", "work", "working", "works", "would",
    "yes", "you", "your",
];

fn is_stop_word(word: &str) -> bool {
    STOP_WORDS.binary_search(&word).is_ok()
}

/// Normalizes a single lowercase alphanumeric slice using the same rules as [`token_set`].
pub(crate) fn normalize_token(raw: &str) -> Option<&str> {
    if raw.chars().count() < 3 {
        return None;
    }
    let folded = if raw.chars().count() > 4
        && raw.ends_with('s')
        && !raw.ends_with("ss")
        && !raw.ends_with("us")
        && !raw.ends_with("is")
    {
        &raw[..raw.len() - 1]
    } else {
        raw
    };
    if folded.chars().count() < 3 || is_stop_word(raw) || is_stop_word(folded) {
        return None;
    }
    Some(folded)
}

/// Tokenizes `input` into normalized lowercase words in order of first appearance.
pub(crate) fn ordered_tokens(input: &str) -> Vec<String> {
    let lower = input.to_lowercase();
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();

    for raw in lower.split(|c: char| !c.is_alphanumeric()) {
        let Some(folded) = normalize_token(raw) else {
            continue;
        };
        if seen.insert(folded.to_string()) {
            ordered.push(folded.to_string());
        }
    }

    ordered
}

/// Tokenizes `input` into a normalized set of meaningful lowercase words.
///
/// Drops tokens shorter than 3 characters, removes common English stop words,
/// and applies a simple plural fold by stripping a trailing `s` from words longer
/// than 4 characters that do not end in `ss`, `us`, or `is`.
pub fn token_set(input: &str) -> BTreeSet<String> {
    let lower = input.to_lowercase();
    let mut set = BTreeSet::new();

    for raw in lower.split(|c: char| !c.is_alphanumeric()) {
        if let Some(folded) = normalize_token(raw) {
            set.insert(folded.to_string());
        }
    }

    set
}

/// Computes the Jaccard similarity (`|a ∩ b| / |a ∪ b|`) between two token sets.
///
/// Returns `0.0` if either set is empty.
pub fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a.intersection(b).count();
    let union = a.len() + b.len() - shared;
    shared as f64 / union as f64
}

/// Computes how much of `query` is covered by `doc` (`|query ∩ doc| / |query|`).
///
/// Returns `0.0` if `query` is empty.
pub fn coverage(query: &BTreeSet<String>, doc: &BTreeSet<String>) -> f64 {
    if query.is_empty() {
        return 0.0;
    }
    let shared = query.intersection(doc).count();
    shared as f64 / query.len() as f64
}

/// Estimates standing context token cost using `~4` characters per token.
pub fn estimate_tokens(input: &str) -> usize {
    input.chars().count().div_ceil(4)
}

/// Parses a duration expression (e.g. `"0"`, `"30"`, `"90d"`, `"2w"`, `"6m"`, `"1y"`) into days.
pub fn parse_duration_days(input: &str) -> Result<u64, PeracError> {
    let trimmed = input.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return Err(PeracError::Validation(
            "duration cannot be empty".to_string(),
        ));
    }

    let (num_str, multiplier) = match trimmed.chars().last() {
        Some(ch) if ch.is_ascii_alphabetic() => {
            let mult = match ch {
                'd' => 1,
                'w' => 7,
                'm' => 30,
                'y' => 365,
                _ => {
                    return Err(PeracError::Validation(format!(
                        "unknown duration unit \"{ch}\" in \"{input}\" — expected d, w, m, or y"
                    )));
                }
            };
            (&trimmed[..trimmed.len() - 1], mult)
        }
        _ => (trimmed.as_str(), 1),
    };

    let num_trimmed = num_str.trim_end();
    if num_trimmed.is_empty() || !num_trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(PeracError::Validation(format!(
            "invalid duration \"{input}\" — expected non-negative integer with optional d/w/m/y unit"
        )));
    }

    let value = num_trimmed
        .parse::<u64>()
        .map_err(|err| PeracError::Validation(format!("invalid duration \"{input}\": {err}")))?;
    value.checked_mul(multiplier).ok_or_else(|| {
        PeracError::Validation(format!("duration \"{input}\" overflows maximum days"))
    })
}

#[cfg(test)]
mod tests {
    use super::STOP_WORDS;

    #[test]
    fn stop_words_are_strictly_sorted() {
        assert!(STOP_WORDS.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
