//! Numbers as people read them.

use crate::text::{count, decimal, tr};

/// A file size the way File Explorer shows it: powers of 1024, labelled KB, MB, GB, so the
/// two agree when the user compares them.
pub(crate) fn bytes(n: u64) -> String {
    if n < 1024 {
        return count!(n, "1 byte", "{n} bytes");
    }
    let (value, digits, unit) = scaled(n);
    let unit = [tr("KB"), tr("MB"), tr("GB"), tr("TB")][unit];
    format!("{} {unit}", decimal(value, digits))
}

/// [`bytes`] in English whatever the language of the window, for the problem report.
pub(crate) fn english_bytes(n: u64) -> String {
    if n < 1024 {
        return format!("{n} bytes");
    }
    let (value, digits, unit) = scaled(n);
    format!("{value:.digits$} {}", ["KB", "MB", "GB", "TB"][unit])
}

/// `n` in the largest fitting unit from KB (0) to TB (3), and how many digits to show.
fn scaled(n: u64) -> (f64, usize, usize) {
    let mut value = n as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < 3 {
        value /= 1024.0;
        unit += 1;
    }
    // Three significant figures at most: "4.6 GB", "38.2 GB", "610 MB".
    (value, if value >= 100.0 { 0 } else { 1 }, unit)
}

/// A context length: "4K" for 4,096 tokens, as model cards and llama.cpp write it.
pub(crate) fn tokens(n: u32) -> String {
    if n >= 1024 && n.is_multiple_of(1024) {
        format!("{}K", n / 1024)
    } else {
        n.to_string()
    }
}

/// A count of tokens in use, in the units of [`tokens`]: "850", "3.2K", "31K".
pub(crate) fn thousands(n: u32) -> String {
    match n {
        0..1024 => n.to_string(),
        1024..10_240 => format!("{}K", decimal(f64::from(n) / 1024.0, 1)),
        _ => format!("{}K", n / 1024),
    }
}

/// How fast a reply was written, next to how fast people read: about 5 tokens a second.
pub(crate) fn pace(tokens_per_second: f64) -> &'static str {
    if tokens_per_second >= 15. {
        tr("Fast")
    } else if tokens_per_second >= 5. {
        tr("At reading pace")
    } else {
        tr("Slower than reading")
    }
}

/// Seconds since 1970.
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// "today", "3 days ago", "2 months ago", "1 year ago": coarse on purpose.
pub(crate) fn ago(now: i64, then: i64) -> String {
    let days = (now - then).max(0) / 86_400;
    match days {
        0 => tr("today").to_owned(),
        1..31 => count!(days, "1 day ago", "{n} days ago"),
        31..365 => count!(days / 30, "1 month ago", "{n} months ago"),
        _ => count!(days / 365, "1 year ago", "{n} years ago"),
    }
}

/// `text` with its first letter capitalized, for an error message that starts a sentence.
/// llama.cpp keeps its own spelling.
pub(crate) fn sentence(text: &str) -> String {
    if text.starts_with("llama.cpp") {
        return text.to_owned();
    }
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{bytes, sentence, tokens};

    #[test]
    fn context_lengths_read_like_model_cards() {
        assert_eq!(tokens(4096), "4K");
        assert_eq!(tokens(40960), "40K");
        assert_eq!(tokens(1000), "1000");
        assert_eq!(tokens(0), "0");
    }

    #[test]
    fn capitalizes_the_first_letter_only() {
        assert_eq!(sentence("cannot read x"), "Cannot read x");
        assert_eq!(sentence("éclair"), "Éclair");
        assert_eq!(sentence(""), "");
        assert_eq!(sentence("llama.cpp stopped"), "llama.cpp stopped");
    }

    #[test]
    fn sizes_read_like_file_explorer() {
        assert_eq!(bytes(0), "0 bytes");
        assert_eq!(bytes(1), "1 byte");
        assert_eq!(bytes(1023), "1023 bytes");
        assert_eq!(bytes(1024), "1.0 KB");
        assert_eq!(bytes(639_446_688), "610 MB");
        assert_eq!(bytes(4_920_000_000), "4.6 GB");
        assert_eq!(bytes(41_000_000_000), "38.2 GB");
        assert_eq!(bytes(u64::MAX), "16777216 TB");
    }
}
