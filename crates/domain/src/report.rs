//! Problem reports: what the app knows about this computer and the failure, as text the user
//! reads before anything is sent, and the GitHub address that opens an issue with it.
//!
//! A report never holds a path, the user's name, a prompt or a reply. Runtime log lines are
//! passed through [`redact`] first.

use std::fmt::Write;

/// The most characters of encoded report put into an address; GitHub refuses addresses
/// much longer than 8,000.
const MAX_ENCODED: usize = 6000;
const MAX_LOG_LINES: usize = 20;
const MAX_LOG_LINE: usize = 200;

/// What kind of problem: each has an issue form of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    ModelDoesNotRun,
    WrongEstimate,
    Other,
}

impl Kind {
    /// The issue form in `.github/ISSUE_TEMPLATE`.
    pub fn template(self) -> &'static str {
        match self {
            Kind::ModelDoesNotRun => "model-does-not-run.yml",
            Kind::WrongEstimate => "wrong-memory-estimate.yml",
            Kind::Other => "bug.yml",
        }
    }
}

/// A graphics card as Windows sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub dedicated: u64,
    pub shared: u64,
    pub driver: Option<String>,
}

/// A model, described by its header, never by its file's path.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModelFacts {
    pub name: String,
    pub architecture: Option<String>,
    pub size_label: Option<String>,
    pub file_type: Option<String>,
    pub file_size: u64,
    pub context_length: Option<u64>,
    /// The memory estimate, one line per device, if there is one.
    pub estimate: Vec<String>,
    /// The memory measured after load, one line per device, if it is loaded.
    pub measured: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Facts {
    pub app_version: String,
    pub windows: Option<String>,
    pub processor: Option<String>,
    pub threads: usize,
    pub memory: u64,
    pub cards: Vec<Card>,
    /// The runtime package, such as "llama.cpp b12977, Vulkan".
    pub runtime: Option<String>,
    /// The devices the runtime found, such as "Vulkan0: AMD Radeon(TM) 680M (shared memory)".
    pub runtime_devices: Vec<String>,
    /// The settings that change how models run, one per line.
    pub settings: Vec<String>,
    pub model: Option<ModelFacts>,
    /// How the runtime stopped, if it did.
    pub exit: Option<String>,
    /// The runtime's last log lines, already redacted.
    pub log: Vec<String>,
}

/// The report as the user sees it and as it goes into the issue.
pub fn text(facts: &Facts) -> String {
    let mut out = String::new();
    let unknown = || "unknown".to_owned();
    let _ = writeln!(out, "App: {}", facts.app_version);
    let _ = writeln!(
        out,
        "Windows: {}",
        facts.windows.clone().unwrap_or_else(unknown)
    );
    let _ = writeln!(
        out,
        "Processor: {}, {} threads",
        facts.processor.clone().unwrap_or_else(unknown),
        facts.threads
    );
    let _ = writeln!(out, "Memory: {}", gb(facts.memory));
    if facts.cards.is_empty() {
        let _ = writeln!(out, "Graphics: none found");
    }
    for card in &facts.cards {
        let _ = writeln!(
            out,
            "Graphics: {}, {} own, {} shared, driver {}",
            card.name,
            gb(card.dedicated),
            gb(card.shared),
            card.driver.as_deref().unwrap_or("unknown")
        );
    }
    let _ = writeln!(
        out,
        "Runtime: {}",
        facts.runtime.as_deref().unwrap_or("not installed")
    );
    for device in &facts.runtime_devices {
        let _ = writeln!(out, "Runtime device: {device}");
    }
    for setting in &facts.settings {
        let _ = writeln!(out, "Setting: {setting}");
    }
    if let Some(model) = &facts.model {
        let mut about = vec![model.name.clone()];
        about.extend(model.architecture.clone());
        about.extend(model.size_label.clone());
        about.extend(model.file_type.clone());
        about.push(gb(model.file_size));
        if let Some(context) = model.context_length {
            about.push(format!("trained context {context}"));
        }
        let _ = writeln!(out, "Model: {}", about.join(", "));
        for line in &model.estimate {
            let _ = writeln!(out, "Estimate: {line}");
        }
        for line in &model.measured {
            let _ = writeln!(out, "Measured: {line}");
        }
    }
    if let Some(exit) = &facts.exit {
        let _ = writeln!(out, "Runtime stopped: {exit}");
    }
    if !facts.log.is_empty() {
        let _ = writeln!(out, "Last runtime log lines:");
        let start = facts.log.len().saturating_sub(MAX_LOG_LINES);
        for line in &facts.log[start..] {
            let line: String = line.chars().take(MAX_LOG_LINE).collect();
            let _ = writeln!(out, "    {line}");
        }
    }
    out
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// `line` with every path and every occurrence of `user` (the account name) replaced, so a
/// log line can be shown and sent.
pub fn redact(line: &str, user: Option<&str>) -> String {
    let mut out = String::with_capacity(line.len());
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let drive = i + 2 < chars.len()
            && chars[i].is_ascii_alphabetic()
            && chars[i + 1] == ':'
            && matches!(chars[i + 2], '\\' | '/')
            && (i == 0 || !chars[i - 1].is_alphanumeric());
        let unc = i + 1 < chars.len() && chars[i] == '\\' && chars[i + 1] == '\\';
        if drive || unc {
            out.push_str("<path>");
            // A path runs to the next quote or the end of the line: paths hold spaces.
            while i < chars.len() && !matches!(chars[i], '\'' | '"' | '\n') {
                i += 1;
            }
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    match user.map(str::trim) {
        Some(user) if user.chars().count() >= 3 => replace_ignoring_case(&out, user, "<user>"),
        _ => out,
    }
}

fn replace_ignoring_case(text: &str, needle: &str, with: &str) -> String {
    let lower = text.to_lowercase();
    let needle = needle.to_lowercase();
    // Lower-casing can change lengths outside ASCII; then match exactly instead.
    if lower.len() != text.len() {
        return text.replace(&needle, with);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = 0;
    for (at, _) in lower.match_indices(&needle) {
        if at < rest {
            continue;
        }
        out.push_str(&text[rest..at]);
        out.push_str(with);
        rest = at + needle.len();
    }
    out.push_str(&text[rest..]);
    out
}

/// The address that opens a new issue on `repository` with the form for `kind`, its title
/// and its system field filled in.
pub fn issue_url(repository: &str, kind: Kind, title: &str, report: &str) -> String {
    let mut body = String::new();
    let mut cut = false;
    for c in report.chars() {
        let mut one = [0; 4];
        let piece = encode(c.encode_utf8(&mut one));
        if body.len() + piece.len() > MAX_ENCODED {
            cut = true;
            break;
        }
        body.push_str(&piece);
    }
    if cut {
        body.push_str(&encode("\n(cut short)\n"));
    }
    format!(
        "{repository}/issues/new?template={}&title={}&system={body}",
        kind.template(),
        encode(title),
    )
}

/// Percent-encoding for a query value: everything but unreserved characters.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_the_user_name_are_removed() {
        let line = r#"llama_model_load: loading model from 'C:\Users\Andrii Y\Litebrisk LLM\models\a.gguf' for andrii y"#;
        assert_eq!(
            redact(line, Some("Andrii Y")),
            "llama_model_load: loading model from '<path>' for <user>"
        );
        assert_eq!(redact(r"open \\server\share\x failed", None), "open <path>");
        assert_eq!(redact("D:/models/x.gguf", None), "<path>");
        // Not a drive: a word ending in a letter before the colon.
        assert_eq!(redact("ratio:\\n", None), "ratio:\\n");
        assert_eq!(
            redact("Vulkan0: AMD Radeon", Some("me")),
            "Vulkan0: AMD Radeon"
        );
        assert_eq!(redact("Привет C:\\x", None), "Привет <path>");
    }

    #[test]
    fn a_report_names_the_hardware_and_the_model_but_no_path() {
        let facts = Facts {
            app_version: "0.1.0".into(),
            windows: Some("Windows 11 Pro 24H2 (build 26100.1)".into()),
            processor: Some("AMD Ryzen 7".into()),
            threads: 16,
            memory: 28_000_000_000,
            cards: vec![Card {
                name: "AMD Radeon(TM) 680M".into(),
                dedicated: 512_000_000,
                shared: 14_000_000_000,
                driver: Some("31.0.24033.1003".into()),
            }],
            runtime: Some("llama.cpp b12977, Vulkan".into()),
            runtime_devices: vec!["Vulkan0: AMD Radeon(TM) 680M, shared memory".into()],
            settings: vec!["Run on: automatic".into()],
            model: Some(ModelFacts {
                name: "Qwen3 14B".into(),
                architecture: Some("qwen3".into()),
                size_label: Some("14B".into()),
                file_type: Some("Q4_K_M".into()),
                file_size: 9_000_000_000,
                context_length: Some(40960),
                estimate: vec!["Vulkan0: 9.0 GB weights".into()],
                measured: vec![],
            }),
            exit: Some("code 1".into()),
            log: (0..30).map(|i| format!("line {i}")).collect(),
        };
        let text = text(&facts);
        assert!(
            text.contains(
                "Graphics: AMD Radeon(TM) 680M, 0.5 GB own, 14.0 GB shared, driver 31.0.24033.1003"
            ),
            "{text}"
        );
        assert!(
            text.contains("Model: Qwen3 14B, qwen3, 14B, Q4_K_M, 9.0 GB, trained context 40960"),
            "{text}"
        );
        assert!(
            !text.contains("line 9\n") && text.contains("line 10\n") && text.contains("line 29\n"),
            "{text}"
        );
    }

    #[test]
    fn the_address_carries_the_form_and_stays_short() {
        let url = issue_url(
            "https://github.com/o/r",
            Kind::WrongEstimate,
            "Estimate & more",
            &"é".repeat(5000),
        );
        assert!(url.starts_with("https://github.com/o/r/issues/new?template=wrong-memory-estimate.yml&title=Estimate%20%26%20more&system="));
        assert!(url.contains("%C3%A9"));
        assert!(url.contains("cut%20short"));
        assert!(url.len() < 7000, "{}", url.len());
        assert_eq!(url.matches('&').count(), 2);
        let short = issue_url("https://github.com/o/r", Kind::Other, "x", "a b");
        assert!(
            short.ends_with("template=bug.yml&title=x&system=a%20b"),
            "{short}"
        );
    }
}
