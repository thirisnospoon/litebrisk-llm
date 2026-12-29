//! The languages of the window (docs/adr/0022-languages.md). The English phrase in the code
//! is the key to its translations.

mod ru;
mod uk;

use std::fmt::{Display, Write as _};
use std::sync::atomic::{AtomicU8, Ordering};

use store::Language;

type Table = &'static [(&'static str, &'static str)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Shown {
    English,
    Russian,
    Ukrainian,
}

static SHOWN: AtomicU8 = AtomicU8::new(Shown::English as u8);

impl Shown {
    fn now() -> Self {
        match SHOWN.load(Ordering::Relaxed) {
            1 => Shown::Russian,
            2 => Shown::Ukrainian,
            _ => Shown::English,
        }
    }

    fn table(self) -> Table {
        match self {
            Shown::English => &[],
            Shown::Russian => ru::PHRASES,
            Shown::Ukrainian => uk::PHRASES,
        }
    }

    fn of(setting: Language, windows: platform::system::DisplayLanguage) -> Self {
        use platform::system::DisplayLanguage;
        match (setting, windows) {
            (Language::Russian, _) | (Language::System, DisplayLanguage::Russian) => Shown::Russian,
            (Language::Ukrainian, _) | (Language::System, DisplayLanguage::Ukrainian) => {
                Shown::Ukrainian
            }
            _ => Shown::English,
        }
    }
}

/// From now on phrases are in `language`.
pub(crate) fn use_language(language: Language) {
    let shown = Shown::of(language, platform::system::display_language());
    SHOWN.store(shown as u8, Ordering::Relaxed);
}

fn find(table: Table, english: &str) -> Option<&'static str> {
    table
        .binary_search_by_key(&english, |(key, _)| key)
        .ok()
        .map(|ix| table[ix].1)
}

/// `english` in the language of the window; itself when there is no translation.
pub(crate) fn tr(english: &str) -> &str {
    find(Shown::now().table(), english).unwrap_or(english)
}

/// `template` with each `{name}` replaced by its value.
pub(crate) fn fill(template: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let value = after.find('}').and_then(|close| {
            let name = &after[..close];
            let value = values.iter().find(|(n, _)| *n == name)?.1;
            Some((value, close))
        });
        if let Some((value, close)) = value {
            let _ = write!(out, "{value}");
            rest = &after[close + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Which of a phrase's forms goes with `n`, in Russian and Ukrainian alike: 1 модель,
/// 2 модели, 5 моделей, 11 моделей, 21 модель.
fn slavic_form(n: u64) -> usize {
    match (n % 10, n % 100) {
        (_, 11..=14) => 2,
        (1, _) => 0,
        (2..=4, _) => 1,
        _ => 2,
    }
}

fn counted_in(table: Table, n: u64, one: &str, many: &str) -> String {
    let form = match find(table, many) {
        Some(forms) => forms
            .split('|')
            .nth(slavic_form(n))
            .or_else(|| forms.split('|').next_back())
            .unwrap_or(many),
        None if n == 1 => one,
        None => many,
    };
    fill(form, &[("n", &n)])
}

/// A phrase about `n` things: `one` for a single one, `many` with `{n}` otherwise.
pub(crate) fn counted(n: u64, one: &str, many: &str) -> String {
    counted_in(Shown::now().table(), n, one, many)
}

/// `value` with `digits` after the decimal point, or comma outside English.
pub(crate) fn decimal(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    match Shown::now() {
        Shown::English => text,
        Shown::Russian | Shown::Ukrainian => text.replace('.', ","),
    }
}

/// `tr!("{model} on {host}", model, host = host_of(server))`: a translated phrase with
/// values.
macro_rules! tr_phrase {
    (@value $name:ident) => { $name };
    (@value $name:ident $value:expr) => { $value };
    ($english:literal $(, $name:ident $(= $value:expr)?)+ $(,)?) => {
        $crate::text::fill(
            $crate::text::tr($english),
            &[$((
                stringify!($name),
                &$crate::text::tr!(@value $name $($value)?) as &dyn std::fmt::Display,
            )),+],
        )
    };
}

/// `count!(n, "1 model", "{n} models")`: a translated phrase with a number of things.
macro_rules! count_phrase {
    ($n:expr, $one:literal, $many:literal) => {
        $crate::text::counted($n as u64, $one, $many)
    };
}

pub(crate) use {count_phrase as count, tr_phrase as tr};

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use platform::system::DisplayLanguage;

    use super::*;

    const TABLES: [(&str, Table); 2] = [("ru", ru::PHRASES), ("uk", uk::PHRASES)];

    /// The string literal `source` starts with, as the compiler reads it.
    fn literal(source: &str) -> Option<String> {
        let mut out = String::new();
        let mut chars = source.trim_start().strip_prefix('"')?.chars().peekable();
        loop {
            match chars.next()? {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    'n' => out.push('\n'),
                    'u' => {
                        chars.next();
                        let hex: String = chars.by_ref().take_while(|c| *c != '}').collect();
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    '\n' => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                    other => out.push(other),
                },
                c => out.push(c),
            }
        }
    }

    /// The literals passed to `call` in `source`.
    fn passed<'a>(source: &'a str, call: &'a str) -> impl Iterator<Item = String> {
        source.match_indices(call).filter_map(move |(at, _)| {
            let before = source[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                return None;
            }
            let rest = &source[at + call.len()..];
            literal(rest)
        })
    }

    fn sources(dir: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("text.rs") {
                let text = std::fs::read_to_string(&path)
                    .unwrap()
                    .replace("\r\n", "\n");
                let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
                found.push(code.to_owned());
            }
        }
    }

    fn phrases() -> BTreeSet<String> {
        let mut files = Vec::new();
        sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let mut all = BTreeSet::new();
        for file in &files {
            for call in ["tr(", "tr!(", "TextArea::new("] {
                all.extend(passed(file, call));
            }
            // The last literal of count!, after the number and the form for one.
            for (at, _) in file.match_indices("count!(") {
                let call = &file[at..];
                let one = call.find('"').unwrap() + 1;
                let many = one + call[one..].find('"').unwrap() + 1;
                let many = many + call[many..].find('"').unwrap();
                all.insert(literal(&call[many..]).unwrap());
            }
        }
        all.extend(runtime::PICKS.iter().map(|p| p.about.to_owned()));
        for bits in ["Q2", "Q4", "Q6", "Q8"] {
            let quality = hub::quality(bits).unwrap();
            all.insert(quality.name().to_owned());
            all.insert(quality.means().to_owned());
        }
        // Placeholders that show the form of an address or a token.
        all.retain(|p| !p.starts_with("https://") && !p.starts_with("hf_"));
        all
    }

    fn values(phrase: &str) -> BTreeSet<&str> {
        phrase
            .split('{')
            .skip(1)
            .filter_map(|p| p.split_once('}').map(|(name, _)| name))
            .collect()
    }

    #[test]
    fn every_phrase_is_translated_and_every_translation_is_used() {
        let phrases = phrases();
        assert!(phrases.len() > 400, "found only {}", phrases.len());
        for (language, table) in TABLES {
            let keys: BTreeSet<String> = table.iter().map(|(k, _)| (*k).to_owned()).collect();
            let missing: Vec<_> = phrases.difference(&keys).collect();
            assert!(missing.is_empty(), "{language} lacks {missing:#?}");
            let unused: Vec<_> = keys.difference(&phrases).collect();
            assert!(unused.is_empty(), "{language} has unused {unused:#?}");
        }
    }

    #[test]
    fn translations_name_the_same_values() {
        for (language, table) in TABLES {
            for (english, translation) in table {
                assert!(!translation.is_empty(), "{language}: {english}");
                let forms: Vec<&str> = translation.split('|').collect();
                let expected = if values(english).contains("n") { 3 } else { 1 };
                assert_eq!(forms.len(), expected, "{language}: {english}");
                for form in forms {
                    assert_eq!(values(form), values(english), "{language}: {english}");
                }
            }
        }
    }

    /// The path in a message is what the user looks for, and the button next to the message
    /// finds its page by it.
    #[test]
    fn paths_to_settings_use_the_names_on_the_pages() {
        for (language, table) in TABLES {
            for (english, translation) in table {
                let Some((_, rest)) = english.split_once("Settings > ") else {
                    continue;
                };
                let page = ["General", "Models", "Network", "About", "Remote servers"]
                    .into_iter()
                    .find(|page| rest.starts_with(page))
                    .unwrap();
                let path = format!(
                    "{} > {}",
                    find(table, "Settings").unwrap(),
                    find(table, page).unwrap()
                );
                assert!(translation.contains(&path), "{language}: {translation}");
            }
        }
    }

    #[test]
    fn tables_are_sorted_for_the_search() {
        for (language, table) in TABLES {
            for pair in table.windows(2) {
                assert!(pair[0].0 < pair[1].0, "{language}: {:?}", pair[1].0);
            }
        }
    }

    #[test]
    fn counts_take_the_right_form() {
        const MODELS: Table = &[("{n} models", "{n} модель|{n} модели|{n} моделей")];
        let ru = |n| counted_in(MODELS, n, "1 model", "{n} models");
        for (n, text) in [
            (0, "0 моделей"),
            (1, "1 модель"),
            (3, "3 модели"),
            (11, "11 моделей"),
            (12, "12 моделей"),
            (21, "21 модель"),
            (102, "102 модели"),
            (111, "111 моделей"),
        ] {
            assert_eq!(ru(n), text);
        }
        assert_eq!(counted_in(&[], 1, "1 model", "{n} models"), "1 model");
        assert_eq!(counted_in(&[], 21, "1 model", "{n} models"), "21 models");
    }

    #[test]
    fn values_go_in_by_name_and_are_not_read_as_phrases() {
        let (a, b) = ("{b}", 2);
        assert_eq!(tr!("{b} then {a}, {c} {", a, b), "2 then {b}, {c} {");
        assert_eq!(tr!("{sum}", sum = b + 1), "3");
    }

    #[test]
    fn windows_decides_unless_the_user_did() {
        use Language as L;
        assert_eq!(
            Shown::of(L::System, DisplayLanguage::Ukrainian),
            Shown::Ukrainian
        );
        assert_eq!(Shown::of(L::System, DisplayLanguage::Other), Shown::English);
        assert_eq!(
            Shown::of(L::English, DisplayLanguage::Russian),
            Shown::English
        );
        assert_eq!(
            Shown::of(L::Russian, DisplayLanguage::Other),
            Shown::Russian
        );
    }
}
