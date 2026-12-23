//! Colors for code in replies: strings, comments, numbers and keywords, by a small lexer per
//! language family. Not a parser: it is wrong in rare corners, and never slower than linear.

use std::ops::Range;

/// Code longer than this is shown without colors.
pub const MAX_HIGHLIGHT: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    Keyword,
    String,
    Comment,
    Number,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    pub range: Range<usize>,
    pub kind: TokenKind,
}

#[derive(Default)]
struct Lang {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    /// Quotes whose strings may span lines.
    multiline_quotes: &'static [char],
    /// `"""` and `'''` strings, as in Python.
    triple_quotes: bool,
    /// `'a'` is a character, `'a` a lifetime.
    rust_chars: bool,
    /// `#` starts a comment only at the start of a word, as in shells.
    hash_needs_space: bool,
    keywords: &'static [&'static str],
    case_insensitive: bool,
}

const C_LIKE_COMMENTS: &[&str] = &["//"];
const C_BLOCK: Option<(&str, &str)> = Some(("/*", "*/"));

const RUST: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];
const PYTHON: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "self", "try",
    "while", "with", "yield",
];
const JS: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "of",
    "private",
    "protected",
    "public",
    "readonly",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "type",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "yield",
];
const C: &[&str] = &[
    "auto",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "constexpr",
    "continue",
    "default",
    "delete",
    "do",
    "double",
    "else",
    "enum",
    "explicit",
    "extern",
    "false",
    "float",
    "for",
    "friend",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "namespace",
    "new",
    "noexcept",
    "nullptr",
    "operator",
    "override",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "template",
    "this",
    "throw",
    "true",
    "try",
    "typedef",
    "typename",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "volatile",
    "while",
];
const JAVA_LIKE: &[&str] = &[
    "abstract",
    "async",
    "await",
    "base",
    "bool",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "data",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "foreach",
    "fun",
    "if",
    "implements",
    "import",
    "in",
    "int",
    "interface",
    "internal",
    "is",
    "long",
    "namespace",
    "new",
    "null",
    "object",
    "out",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "readonly",
    "return",
    "sealed",
    "short",
    "static",
    "string",
    "struct",
    "super",
    "switch",
    "this",
    "throw",
    "throws",
    "true",
    "try",
    "using",
    "val",
    "var",
    "virtual",
    "void",
    "when",
    "while",
];
const GO: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "false",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "nil",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "true",
    "type",
    "var",
];
const SWIFT: &[&str] = &[
    "as",
    "break",
    "case",
    "catch",
    "class",
    "continue",
    "default",
    "defer",
    "do",
    "else",
    "enum",
    "extension",
    "false",
    "for",
    "func",
    "guard",
    "if",
    "import",
    "in",
    "init",
    "let",
    "nil",
    "private",
    "protocol",
    "public",
    "return",
    "self",
    "static",
    "struct",
    "switch",
    "throw",
    "throws",
    "true",
    "try",
    "var",
    "where",
    "while",
];
const PHP: &[&str] = &[
    "array",
    "as",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "echo",
    "else",
    "elseif",
    "extends",
    "false",
    "finally",
    "fn",
    "for",
    "foreach",
    "function",
    "if",
    "implements",
    "interface",
    "namespace",
    "new",
    "null",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "use",
    "while",
];
const RUBY: &[&str] = &[
    "begin", "break", "case", "class", "def", "do", "else", "elsif", "end", "ensure", "false",
    "for", "if", "in", "module", "next", "nil", "not", "or", "and", "raise", "require", "rescue",
    "return", "self", "then", "true", "unless", "until", "when", "while", "yield",
];
const SHELL: &[&str] = &[
    "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if", "in",
    "local", "return", "then", "until", "while",
];
const POWERSHELL: &[&str] = &[
    "begin", "break", "catch", "continue", "do", "else", "elseif", "end", "exit", "false",
    "finally", "foreach", "function", "if", "in", "param", "process", "return", "switch", "throw",
    "true", "try", "until", "while",
];
const SQL: &[&str] = &[
    "add",
    "all",
    "alter",
    "and",
    "as",
    "asc",
    "between",
    "by",
    "case",
    "create",
    "default",
    "delete",
    "desc",
    "distinct",
    "drop",
    "else",
    "end",
    "exists",
    "foreign",
    "from",
    "group",
    "having",
    "in",
    "index",
    "inner",
    "insert",
    "into",
    "is",
    "join",
    "key",
    "left",
    "like",
    "limit",
    "not",
    "null",
    "on",
    "or",
    "order",
    "outer",
    "primary",
    "references",
    "right",
    "select",
    "set",
    "table",
    "then",
    "union",
    "unique",
    "update",
    "values",
    "view",
    "when",
    "where",
    "with",
];
const DATA: &[&str] = &["false", "no", "null", "true", "yes"];

fn lang(name: &str) -> Option<Lang> {
    let name = name.trim().to_ascii_lowercase();
    let c_like = |keywords| Lang {
        line_comments: C_LIKE_COMMENTS,
        block_comment: C_BLOCK,
        quotes: &['"', '\''],
        keywords,
        ..Lang::default()
    };
    Some(match name.as_str() {
        "rust" | "rs" => Lang {
            quotes: &['"', '\''],
            multiline_quotes: &['"'],
            rust_chars: true,
            ..c_like(RUST)
        },
        "python" | "py" => Lang {
            line_comments: &["#"],
            quotes: &['"', '\''],
            triple_quotes: true,
            keywords: PYTHON,
            ..Lang::default()
        },
        "javascript" | "js" | "jsx" | "typescript" | "ts" | "tsx" | "mjs" => Lang {
            quotes: &['"', '\'', '`'],
            multiline_quotes: &['`'],
            ..c_like(JS)
        },
        "c" | "h" | "cpp" | "c++" | "cc" | "hpp" | "cxx" => c_like(C),
        "java" | "kotlin" | "kt" | "csharp" | "c#" | "cs" | "scala" | "dart" => c_like(JAVA_LIKE),
        "go" | "golang" => Lang {
            quotes: &['"', '\'', '`'],
            multiline_quotes: &['`'],
            ..c_like(GO)
        },
        "swift" => c_like(SWIFT),
        "php" => Lang {
            line_comments: &["//", "#"],
            ..c_like(PHP)
        },
        "ruby" | "rb" => Lang {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: RUBY,
            ..Lang::default()
        },
        "bash" | "sh" | "shell" | "zsh" | "console" => Lang {
            line_comments: &["#"],
            quotes: &['"', '\''],
            multiline_quotes: &['"', '\''],
            hash_needs_space: true,
            keywords: SHELL,
            ..Lang::default()
        },
        "powershell" | "ps1" | "pwsh" | "ps" => Lang {
            line_comments: &["#"],
            block_comment: Some(("<#", "#>")),
            quotes: &['"', '\''],
            multiline_quotes: &['"', '\''],
            keywords: POWERSHELL,
            case_insensitive: true,
            ..Lang::default()
        },
        "sql" | "sqlite" | "postgresql" | "mysql" => Lang {
            line_comments: &["--"],
            block_comment: C_BLOCK,
            quotes: &['\'', '"'],
            multiline_quotes: &['\''],
            keywords: SQL,
            case_insensitive: true,
            ..Lang::default()
        },
        "json" | "jsonc" => Lang {
            line_comments: C_LIKE_COMMENTS,
            block_comment: C_BLOCK,
            quotes: &['"'],
            keywords: DATA,
            ..Lang::default()
        },
        "yaml" | "yml" | "toml" | "ini" => Lang {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: DATA,
            ..Lang::default()
        },
        "css" | "scss" | "less" => Lang {
            block_comment: C_BLOCK,
            quotes: &['"', '\''],
            ..Lang::default()
        },
        "html" | "xml" | "svg" | "vue" => Lang {
            block_comment: Some(("<!--", "-->")),
            quotes: &['"', '\''],
            multiline_quotes: &['"', '\''],
            ..Lang::default()
        },
        _ => return None,
    })
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The colored ranges of `text` in language `lang`, in order and not overlapping; empty for a
/// language it does not know or code longer than `MAX_HIGHLIGHT`.
pub fn highlight(lang_name: &str, text: &str) -> Vec<Token> {
    let Some(lang) = lang(lang_name) else {
        return Vec::new();
    };
    if text.len() > MAX_HIGHLIGHT {
        return Vec::new();
    }
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut push = |start: usize, end: usize, kind| {
        if end > start {
            tokens.push(Token {
                range: start..end,
                kind,
            });
        }
    };
    while i < text.len() {
        let rest = &text[i..];
        let prev = text[..i].chars().next_back();

        if let Some((open, close)) = lang.block_comment
            && rest.starts_with(open)
        {
            let end = rest[open.len()..]
                .find(close)
                .map_or(text.len(), |e| i + open.len() + e + close.len());
            push(i, end, TokenKind::Comment);
            i = end;
            continue;
        }
        if let Some(marker) = lang.line_comments.iter().find(|m| rest.starts_with(**m)) {
            let at_word = prev.is_none_or(char::is_whitespace);
            if !(lang.hash_needs_space && *marker == "#" && !at_word) {
                let end = rest.find('\n').map_or(text.len(), |e| i + e);
                push(i, end, TokenKind::Comment);
                i = end;
                continue;
            }
        }
        let Some(c) = rest.chars().next() else {
            break;
        };
        if lang.triple_quotes && (rest.starts_with("\"\"\"") || rest.starts_with("'''")) {
            let fence = &rest[..3];
            let end = rest[3..].find(fence).map_or(text.len(), |e| i + 3 + e + 3);
            push(i, end, TokenKind::String);
            i = end;
            continue;
        }
        if lang.quotes.contains(&c) {
            if lang.rust_chars && c == '\'' && !is_char_literal(rest) {
                i += 1;
                continue;
            }
            let end = string_end(text, i, c, lang.multiline_quotes.contains(&c));
            push(i, end, TokenKind::String);
            i = end;
            continue;
        }
        if c.is_ascii_digit() && !prev.is_some_and(is_ident) {
            let len = rest
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '.'))
                .unwrap_or(rest.len());
            push(i, i + len, TokenKind::Number);
            i += len;
            continue;
        }
        if is_ident(c) {
            let len = rest.find(|ch: char| !is_ident(ch)).unwrap_or(rest.len());
            let word = &rest[..len];
            let keyword = if lang.case_insensitive {
                lang.keywords.iter().any(|k| k.eq_ignore_ascii_case(word))
            } else {
                lang.keywords.contains(&word)
            };
            if keyword && !prev.is_some_and(|p| p == '$' || p == '-') {
                push(i, i + len, TokenKind::Keyword);
            }
            i += len;
            continue;
        }
        i += c.len_utf8();
    }
    tokens
}

/// Where the string opened by `quote` at `start` ends: after its closing quote, at the end
/// of the line for a one-line string left open, or at the end of the text.
fn string_end(text: &str, start: usize, quote: char, multiline: bool) -> usize {
    let mut chars = text[start..].char_indices().skip(1);
    while let Some((at, ch)) = chars.next() {
        match ch {
            '\\' => {
                chars.next();
            }
            '\n' if !multiline => return start + at,
            _ if ch == quote => return start + at + ch.len_utf8(),
            _ => {}
        }
    }
    text.len()
}

/// Rust: `'a'` and `'\n'` are characters; `'a` in `&'a str` is a lifetime.
fn is_char_literal(rest: &str) -> bool {
    let mut chars = rest.chars().skip(1);
    match chars.next() {
        Some('\\') => true,
        Some(_) => chars.next() == Some('\''),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(lang: &str, text: &str) -> Vec<(&'static str, String)> {
        highlight(lang, text)
            .into_iter()
            .map(|t| {
                let kind = match t.kind {
                    TokenKind::Keyword => "kw",
                    TokenKind::String => "str",
                    TokenKind::Comment => "com",
                    TokenKind::Number => "num",
                };
                (kind, text[t.range].to_owned())
            })
            .collect()
    }

    fn pairs(v: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
        v.iter().map(|(k, s)| (*k, (*s).to_owned())).collect()
    }

    #[test]
    fn rust_keywords_strings_comments_numbers_and_lifetimes() {
        assert_eq!(
            kinds(
                "rust",
                "fn f<'a>(s: &'a str) -> u8 { let c = 'x'; \"hi\\\"\" // done\n 0x1F }"
            ),
            pairs(&[
                ("kw", "fn"),
                ("kw", "let"),
                ("str", "'x'"),
                ("str", "\"hi\\\"\""),
                ("com", "// done"),
                ("num", "0x1F"),
            ])
        );
    }

    #[test]
    fn python_triple_quotes_and_hash_comments() {
        assert_eq!(
            kinds(
                "Python",
                "def f(x):\n    \"\"\"doc\nmore\"\"\"\n    return x1 + 2.5  # c"
            ),
            pairs(&[
                ("kw", "def"),
                ("str", "\"\"\"doc\nmore\"\"\""),
                ("kw", "return"),
                ("num", "2.5"),
                ("com", "# c"),
            ])
        );
    }

    #[test]
    fn shells_treat_a_hash_inside_a_word_as_text() {
        assert_eq!(
            kinds("bash", "echo $# a#b # real"),
            pairs(&[("com", "# real")])
        );
        assert_eq!(
            kinds("powershell", "If ($x) { Write-Host 'y' } <# block #>"),
            pairs(&[("kw", "If"), ("str", "'y'"), ("com", "<# block #>")])
        );
    }

    #[test]
    fn sql_keywords_ignore_case() {
        assert_eq!(
            kinds("sql", "SELECT a FROM t -- why\nwhere b = 'x'"),
            pairs(&[
                ("kw", "SELECT"),
                ("kw", "FROM"),
                ("com", "-- why"),
                ("kw", "where"),
                ("str", "'x'"),
            ])
        );
    }

    #[test]
    fn unclosed_strings_and_comments_end_where_they_must() {
        assert_eq!(
            kinds("js", "let s = \"open\nlet t = `a\nb` /* to end"),
            pairs(&[
                ("kw", "let"),
                ("str", "\"open"),
                ("kw", "let"),
                ("str", "`a\nb`"),
                ("com", "/* to end"),
            ])
        );
    }

    #[test]
    fn unknown_languages_and_huge_code_get_no_colors() {
        assert!(highlight("", "fn main() {}").is_empty());
        assert!(highlight("brainfuck", "+++").is_empty());
        assert!(highlight("rust", &"fn ".repeat(MAX_HIGHLIGHT)).is_empty());
    }

    #[test]
    fn ranges_stay_on_character_boundaries() {
        let text = "let é = \"ü\"; // ж\n'ß' 1";
        for lang in ["rust", "js", "python", "sql", "bash", "html"] {
            for t in highlight(lang, text) {
                assert!(text.is_char_boundary(t.range.start), "{lang}");
                assert!(text.is_char_boundary(t.range.end), "{lang}");
            }
        }
    }
}
