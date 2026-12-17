//! Numbers as people read them.

/// A file size the way File Explorer shows it: powers of 1024, labelled KB, MB, GB, so the
/// two agree when the user compares them.
pub(crate) fn bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n == 1 {
        return "1 byte".to_owned();
    }
    if n < 1024 {
        return format!("{n} bytes");
    }
    let mut value = n as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    // Three significant figures at most: "4.6 GB", "38.2 GB", "610 MB".
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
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
        1024..10_240 => format!("{:.1}K", f64::from(n) / 1024.0),
        _ => format!("{}K", n / 1024),
    }
}

/// "today", "3 days ago", "2 months ago", "1 year ago": coarse on purpose.
pub(crate) fn ago(now: i64, then: i64) -> String {
    let days = (now - then).max(0) / 86_400;
    let (n, unit) = match days {
        0 => return "today".to_owned(),
        1..31 => (days, "day"),
        31..365 => (days / 30, "month"),
        _ => (days / 365, "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// `text` with its first letter capitalized, for an error message that starts a sentence.
pub(crate) fn sentence(text: &str) -> String {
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
