//! Syntax colouring for fenced code blocks. Small hand-written tokenizers, no grammar files:
//! keywords, strings, numbers, comments, types, function calls and a few language specials
//! (JSON / YAML / TOML keys, HTML tags, CSS properties, diff lines). Only a language written
//! after the fence and known here is coloured; the language is never guessed.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tok {
    Keyword = 0,
    String = 1,
    Number = 2,
    Comment = 3,
    Type = 4,
    Function = 5,
    /// Preprocessor lines, attributes, decorators, macros, TeX commands.
    Meta = 6,
    /// HTML / XML tag names, CSS selectors.
    Tag = 7,
    /// Keys (JSON, YAML, TOML), HTML attributes, CSS properties.
    Attr = 8,
    /// `$var` (shell, PHP).
    Variable = 9,
    Inserted = 10,
    Deleted = 11,
}

pub const TOK_KINDS: usize = 12;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Code,
    Json,
    Yaml,
    Toml,
    Markup,
    Css,
    Diff,
}

struct Lang {
    mode: Mode,
    line: &'static [&'static str],
    block: &'static [(&'static str, &'static str)],
    quotes: &'static str,
    triple: bool,
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    literals: &'static [&'static str],
    case_insensitive: bool,
    /// Capitalised identifiers are types.
    upper_types: bool,
    /// `#` at the start of a line begins a preprocessor line (C family).
    hash_meta: bool,
    /// `@name` is an annotation / decorator.
    at_meta: bool,
    /// `#[…]` attributes and `name!` macros (Rust).
    rust_meta: bool,
    dollar_vars: bool,
    /// `\command` (TeX).
    backslash_meta: bool,
}

const BASE: Lang = Lang {
    mode: Mode::Code,
    line: &[],
    block: &[],
    quotes: "\"'",
    triple: false,
    keywords: &[],
    types: &[],
    literals: &["true", "false"],
    case_insensitive: false,
    upper_types: false,
    hash_meta: false,
    at_meta: false,
    rust_meta: false,
    dollar_vars: false,
    backslash_meta: false,
};

const C_COMMENTS: &[(&str, &str)] = &[("/*", "*/")];

fn lang(name: &str) -> Option<Lang> {
    let n = name.trim().to_ascii_lowercase();
    let l = match n.as_str() {
        "rust" | "rs" => Lang {
            line: &["//"],
            block: C_COMMENTS,
            quotes: "\"",
            keywords: &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "type", "unsafe", "use", "where", "while",
            ],
            types: &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str"],
            literals: &["true", "false", "None", "Some", "Ok", "Err"],
            upper_types: true,
            rust_meta: true,
            ..BASE
        },
        "swift" => Lang {
            line: &["//"],
            block: C_COMMENTS,
            quotes: "\"",
            triple: true,
            keywords: &[
                "actor", "as", "associatedtype", "async", "await", "break", "case", "catch", "class", "continue", "default", "defer", "deinit", "do", "else", "enum", "extension", "fallthrough", "fileprivate", "for", "func", "guard", "if", "import", "in", "init", "inout", "internal", "is", "let", "mutating", "open", "operator", "override", "private", "protocol", "public", "repeat", "rethrows", "return", "self", "Self", "static", "struct", "subscript", "super", "switch", "throw", "throws", "try", "typealias", "var", "weak", "where", "while",
            ],
            literals: &["true", "false", "nil"],
            upper_types: true,
            at_meta: true,
            hash_meta: true,
            ..BASE
        },
        "python" | "py" | "python3" => Lang {
            line: &["#"],
            triple: true,
            keywords: &[
                "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "match", "case", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
            ],
            types: &["int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "object"],
            literals: &["True", "False", "None", "self"],
            upper_types: true,
            at_meta: true,
            ..BASE
        },
        "javascript" | "js" | "jsx" | "mjs" | "cjs" | "typescript" | "ts" | "tsx" => Lang {
            line: &["//"],
            block: C_COMMENTS,
            quotes: "\"'`",
            keywords: &[
                "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "enum", "export", "extends", "finally", "for", "from", "function", "if", "implements", "import", "in", "instanceof", "interface", "let", "new", "of", "private", "protected", "public", "readonly", "return", "static", "super", "switch", "this", "throw", "try", "type", "typeof", "var", "void", "while", "with", "yield",
            ],
            types: &["string", "number", "boolean", "any", "unknown", "never", "object", "symbol", "bigint"],
            literals: &["true", "false", "null", "undefined", "NaN", "Infinity"],
            upper_types: true,
            at_meta: true,
            ..BASE
        },
        "c" | "h" | "cpp" | "c++" | "cc" | "cxx" | "hpp" | "objc" | "objective-c" | "m" | "mm" => Lang {
            line: &["//"],
            block: C_COMMENTS,
            keywords: &[
                "auto", "break", "case", "catch", "class", "const", "constexpr", "continue", "default", "delete", "do", "else", "enum", "explicit", "extern", "for", "friend", "goto", "if", "inline", "namespace", "new", "noexcept", "operator", "private", "protected", "public", "register", "return", "sizeof", "static", "struct", "switch", "template", "this", "throw", "try", "typedef", "typename", "union", "using", "virtual", "volatile", "while", "@interface", "@implementation", "@end", "@property",
            ],
            types: &["void", "char", "short", "int", "long", "float", "double", "signed", "unsigned", "bool", "size_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int8_t", "int16_t", "int32_t", "int64_t", "id", "BOOL"],
            literals: &["true", "false", "NULL", "nullptr", "nil", "YES", "NO"],
            hash_meta: true,
            ..BASE
        },
        "java" | "kotlin" | "kt" | "kts" | "scala" | "csharp" | "cs" | "c#" | "dart" => Lang {
            line: &["//"],
            block: C_COMMENTS,
            triple: true,
            keywords: &[
                "abstract", "as", "async", "await", "break", "case", "catch", "class", "companion", "const", "continue", "data", "def", "default", "do", "else", "enum", "extends", "final", "finally", "for", "fun", "if", "implements", "import", "in", "interface", "internal", "is", "lateinit", "namespace", "new", "object", "open", "override", "package", "private", "protected", "public", "return", "sealed", "static", "super", "suspend", "switch", "this", "throw", "throws", "try", "using", "val", "var", "void", "when", "while", "yield",
            ],
            types: &["int", "long", "short", "byte", "float", "double", "boolean", "char", "string", "bool", "decimal", "object", "dynamic"],
            literals: &["true", "false", "null"],
            upper_types: true,
            at_meta: true,
            ..BASE
        },
        "go" | "golang" => Lang {
            line: &["//"],
            block: C_COMMENTS,
            quotes: "\"'`",
            keywords: &[
                "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var",
            ],
            types: &["int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64", "float32", "float64", "string", "bool", "byte", "rune", "error", "any"],
            literals: &["true", "false", "nil", "iota"],
            ..BASE
        },
        "shell" | "sh" | "bash" | "zsh" | "console" | "fish" => Lang {
            line: &["#"],
            keywords: &[
                "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "return", "export", "local", "readonly", "set", "unset", "source", "exit", "echo", "cd",
            ],
            dollar_vars: true,
            ..BASE
        },
        "sql" | "mysql" | "postgresql" | "sqlite" => Lang {
            line: &["--"],
            block: C_COMMENTS,
            quotes: "'\"",
            keywords: &[
                "select", "from", "where", "and", "or", "not", "insert", "into", "values", "update", "set", "delete", "create", "table", "drop", "alter", "add", "index", "primary", "key", "foreign", "references", "join", "left", "right", "inner", "outer", "on", "group", "by", "order", "having", "limit", "offset", "as", "distinct", "union", "all", "case", "when", "then", "else", "end", "is", "in", "like", "between", "exists", "default", "unique", "with", "begin", "commit", "rollback",
            ],
            types: &["int", "integer", "bigint", "text", "varchar", "char", "real", "float", "double", "boolean", "date", "timestamp", "blob", "numeric"],
            literals: &["true", "false", "null"],
            case_insensitive: true,
            ..BASE
        },
        "lua" => Lang {
            line: &["--"],
            keywords: &["and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in", "local", "not", "or", "repeat", "return", "then", "until", "while"],
            literals: &["true", "false", "nil"],
            ..BASE
        },
        "ruby" | "rb" => Lang {
            line: &["#"],
            keywords: &[
                "begin", "break", "case", "class", "def", "defined?", "do", "else", "elsif", "end", "ensure", "for", "if", "in", "module", "next", "redo", "rescue", "retry", "return", "self", "super", "then", "unless", "until", "when", "while", "yield",
            ],
            literals: &["true", "false", "nil"],
            upper_types: true,
            ..BASE
        },
        "php" => Lang {
            line: &["//", "#"],
            block: C_COMMENTS,
            keywords: &[
                "abstract", "as", "break", "case", "catch", "class", "const", "continue", "default", "do", "echo", "else", "elseif", "extends", "final", "for", "foreach", "function", "if", "implements", "interface", "namespace", "new", "private", "protected", "public", "return", "static", "switch", "throw", "trait", "try", "use", "while",
            ],
            literals: &["true", "false", "null"],
            dollar_vars: true,
            upper_types: true,
            ..BASE
        },
        "latex" | "tex" => Lang { line: &["%"], quotes: "", backslash_meta: true, literals: &[], ..BASE },
        "json" | "jsonc" | "json5" => Lang { mode: Mode::Json, line: &["//"], block: C_COMMENTS, quotes: "\"", literals: &["true", "false", "null"], ..BASE },
        "yaml" | "yml" => Lang { mode: Mode::Yaml, line: &["#"], literals: &["true", "false", "null", "yes", "no", "on", "off", "~"], ..BASE },
        "toml" | "ini" | "cfg" | "conf" => Lang { mode: Mode::Toml, line: &["#", ";"], literals: &["true", "false"], ..BASE },
        "html" | "xml" | "svg" | "xhtml" | "plist" | "vue" => Lang { mode: Mode::Markup, block: &[("<!--", "-->")], literals: &[], ..BASE },
        "css" | "scss" | "less" => Lang { mode: Mode::Css, line: &[], block: C_COMMENTS, literals: &[], ..BASE },
        "diff" | "patch" => Lang { mode: Mode::Diff, ..BASE },
        _ => return None,
    };
    Some(l)
}

/// Whether `lang` is coloured.
pub fn known(name: &str) -> bool {
    lang(name).is_some()
}

/// Coloured ranges of `code` (byte ranges, sorted, not overlapping). Empty for an unknown language.
pub fn highlight(lang_name: &str, code: &str) -> Vec<(Range<usize>, Tok)> {
    let Some(l) = lang(lang_name) else { return Vec::new() };
    match l.mode {
        Mode::Diff => diff(code),
        Mode::Markup => markup(&l, code),
        _ => Scanner { l: &l, s: code, out: Vec::new() }.run(),
    }
}

struct Scanner<'a> {
    l: &'a Lang,
    s: &'a str,
    out: Vec<(Range<usize>, Tok)>,
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Scanner<'_> {
    fn push(&mut self, r: Range<usize>, t: Tok) {
        if !r.is_empty() {
            self.out.push((r, t));
        }
    }

    fn line_end(&self, i: usize) -> usize {
        self.s[i..].find('\n').map_or(self.s.len(), |k| i + k)
    }

    /// End of a string starting with the quote at `i` (escapes skipped; a plain string ends at
    /// the line end if never closed).
    fn string_end(&self, i: usize, q: char) -> usize {
        let b = self.s.as_bytes();
        if self.l.triple && self.s[i..].starts_with(&format!("{q}{q}{q}")) {
            let pat = format!("{q}{q}{q}");
            return self.s[i + 3..].find(&pat).map_or(self.s.len(), |k| i + 3 + k + 3);
        }
        let mut j = i + q.len_utf8();
        while j < b.len() {
            match b[j] {
                b'\\' => j += 2,
                b'\n' if q != '`' => return j,
                c if c as char == q => return j + 1,
                _ => j += 1,
            }
        }
        b.len().min(j)
    }

    fn at_line_start(&self, i: usize) -> bool {
        self.s[..i].rsplit('\n').next().is_none_or(|before| before.trim().is_empty())
    }

    fn run(mut self) -> Vec<(Range<usize>, Tok)> {
        let s = self.s;
        let b = s.as_bytes();
        let mut i = 0;
        // Brace depth for CSS (properties inside, selectors outside).
        let mut depth = 0i32;
        while i < b.len() {
            let rest = &s[i..];
            let c = rest.chars().next().unwrap_or(' ');
            if self.l.line.iter().any(|p| rest.starts_with(*p)) {
                // YAML / TOML / shell: `#` only starts a comment at a word boundary.
                let boundary = i == 0 || b[i - 1].is_ascii_whitespace();
                if !(c == '#' && !boundary && self.l.mode != Mode::Code) {
                    let e = self.line_end(i);
                    self.push(i..e, Tok::Comment);
                    i = e;
                    continue;
                }
            }
            if let Some((_, close)) = self.l.block.iter().find(|(o, _)| rest.starts_with(*o)) {
                let e = rest[2..].find(close).map_or(s.len(), |k| i + 2 + k + close.len());
                self.push(i..e, Tok::Comment);
                i = e;
                continue;
            }
            if self.l.quotes.contains(c) {
                let e = self.string_end(i, c);
                // JSON key: a string followed by `:`.
                let key = self.l.mode == Mode::Json && s[e..].trim_start().starts_with(':');
                self.push(i..e, if key { Tok::Attr } else { Tok::String });
                i = e.max(i + 1);
                continue;
            }
            if self.l.hash_meta && c == '#' && self.at_line_start(i) {
                let e = self.line_end(i);
                self.push(i..e, Tok::Meta);
                i = e;
                continue;
            }
            if self.l.rust_meta && rest.starts_with("#[") || self.l.rust_meta && rest.starts_with("#![") {
                let e = rest.find(']').map_or(self.line_end(i), |k| i + k + 1);
                self.push(i..e, Tok::Meta);
                i = e;
                continue;
            }
            if self.l.at_meta && c == '@' && rest[1..].starts_with(is_ident_start) {
                let e = i + 1 + rest[1..].find(|ch: char| !is_ident(ch) && ch != '.').unwrap_or(rest.len() - 1);
                self.push(i..e, Tok::Meta);
                i = e;
                continue;
            }
            if self.l.dollar_vars && c == '$' && rest.len() > 1 {
                let e = if rest[1..].starts_with('{') {
                    rest.find('}').map_or(i + 1, |k| i + k + 1)
                } else {
                    i + 1 + rest[1..].find(|ch: char| !is_ident(ch)).unwrap_or(rest.len() - 1)
                };
                if e > i + 1 {
                    self.push(i..e, Tok::Variable);
                    i = e;
                    continue;
                }
            }
            if self.l.backslash_meta && c == '\\' {
                let e = i + 1 + rest[1..].find(|ch: char| !ch.is_ascii_alphabetic()).unwrap_or(rest.len() - 1).max(1);
                self.push(i..e.min(s.len()), Tok::Meta);
                i = e.min(s.len()).max(i + 1);
                continue;
            }
            match self.l.mode {
                Mode::Yaml if self.yaml_key(i) => {
                    let e = i + rest.find(':').unwrap_or(0);
                    self.push(i..e, Tok::Attr);
                    i = e + 1;
                    continue;
                }
                Mode::Toml if self.at_line_start(i) && c == '[' => {
                    let e = rest.find(']').map_or(self.line_end(i), |k| i + k + 1);
                    self.push(i..e, Tok::Type);
                    i = e;
                    continue;
                }
                Mode::Toml if self.at_line_start(i) && is_ident_start(c) => {
                    let e = i + rest.find(['=', '\n']).unwrap_or(rest.len());
                    let key_end = i + s[i..e].trim_end().len();
                    if s[e..].starts_with('=') {
                        self.push(i..key_end, Tok::Attr);
                        i = e;
                        continue;
                    }
                }
                Mode::Css => {
                    match c {
                        '{' => depth += 1,
                        '}' => depth = (depth - 1).max(0),
                        _ => {}
                    }
                    if c == '@' {
                        let e = i + 1 + rest[1..].find(|ch: char| !is_ident(ch) && ch != '-').unwrap_or(rest.len() - 1);
                        self.push(i..e, Tok::Meta);
                        i = e;
                        continue;
                    }
                    if depth == 0 && (is_ident_start(c) || c == '.' || c == '#' || c == ':') {
                        let e = i + rest.find(['{', ',', '\n']).unwrap_or(rest.len());
                        self.push(i..i + s[i..e].trim_end().len(), Tok::Tag);
                        i = e;
                        continue;
                    }
                    if depth > 0 && (is_ident_start(c) || c == '-') && self.css_property(i) {
                        let e = i + rest.find(':').unwrap_or(0);
                        self.push(i..e, Tok::Attr);
                        i = e + 1;
                        continue;
                    }
                    if depth > 0 && c == '#' {
                        let e = i + 1 + rest[1..].find(|ch: char| !ch.is_ascii_hexdigit()).unwrap_or(rest.len() - 1);
                        self.push(i..e, Tok::Number);
                        i = e;
                        continue;
                    }
                }
                _ => {}
            }
            let prev_ident = i > 0 && s[..i].chars().next_back().is_some_and(is_ident);
            if c.is_ascii_digit() && !prev_ident {
                let e = i + rest
                    .char_indices()
                    .find(|&(k, ch)| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '%' || (ch == '.' && !rest[k + 1..].starts_with('.'))))
                    .map_or(rest.len(), |(k, _)| k);
                self.push(i..e, Tok::Number);
                i = e;
                continue;
            }
            if is_ident_start(c) && !prev_ident {
                let e = i + rest.find(|ch: char| !is_ident(ch) && !(self.l.mode == Mode::Css && ch == '-')).unwrap_or(rest.len());
                let word = &s[i..e];
                let after = s[e..].trim_start_matches([' ', '\t']);
                let kind = self.word(word, after);
                if let Some(k) = kind {
                    self.push(i..e, k);
                }
                i = e;
                continue;
            }
            i += c.len_utf8();
        }
        self.out
    }

    fn word(&self, w: &str, after: &str) -> Option<Tok> {
        let eq = |list: &[&str]| {
            if self.l.case_insensitive { list.iter().any(|k| k.eq_ignore_ascii_case(w)) } else { list.contains(&w) }
        };
        if self.l.mode != Mode::Code {
            return if eq(self.l.literals) { Some(Tok::Number) } else { None };
        }
        if eq(self.l.literals) {
            Some(Tok::Number)
        } else if eq(self.l.keywords) {
            Some(Tok::Keyword)
        } else if eq(self.l.types) {
            Some(Tok::Type)
        } else if self.l.rust_meta && after.starts_with('!') && !after.starts_with("!=") {
            Some(Tok::Meta)
        } else if after.starts_with('(') {
            Some(Tok::Function)
        } else if self.l.upper_types && w.starts_with(|c: char| c.is_uppercase()) {
            Some(Tok::Type)
        } else {
            None
        }
    }

    /// `key:` (or `- key:`) at the start of a YAML line.
    fn yaml_key(&self, i: usize) -> bool {
        let line_start = self.s[..i].rfind('\n').map_or(0, |k| k + 1);
        let before = self.s[line_start..i].trim_start().trim_start_matches("- ").trim();
        if !before.is_empty() {
            return false;
        }
        let rest = &self.s[i..self.line_end(i)];
        match rest.find(':') {
            Some(k) => rest[k + 1..].is_empty() || rest[k + 1..].starts_with([' ', '\t']) && !rest[..k].contains(['"', '\'', '#']),
            None => false,
        }
    }

    fn css_property(&self, i: usize) -> bool {
        let rest = &self.s[i..self.line_end(i)];
        rest.find(':').is_some_and(|k| rest[..k].chars().all(|c| is_ident(c) || c == '-') && !rest[..k].is_empty())
    }
}

fn diff(code: &str) -> Vec<(Range<usize>, Tok)> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in code.split('\n') {
        let r = at..at + line.len();
        let t = if line.starts_with("+++") || line.starts_with("---") || line.starts_with("diff ") || line.starts_with("index ") {
            Some(Tok::Comment)
        } else if line.starts_with("@@") {
            Some(Tok::Meta)
        } else if line.starts_with('+') {
            Some(Tok::Inserted)
        } else if line.starts_with('-') {
            Some(Tok::Deleted)
        } else {
            None
        };
        if let (Some(t), false) = (t, r.is_empty()) {
            out.push((r, t));
        }
        at += line.len() + 1;
    }
    out
}

fn markup(l: &Lang, code: &str) -> Vec<(Range<usize>, Tok)> {
    let mut out = Vec::new();
    let b = code.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let rest = &code[i..];
        if let Some((_, close)) = l.block.iter().find(|(o, _)| rest.starts_with(*o)) {
            let e = rest.find(close).map_or(code.len(), |k| i + k + close.len());
            out.push((i..e, Tok::Comment));
            i = e;
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            let e = rest.find('>').map_or(code.len(), |k| i + k + 1);
            out.push((i..e, Tok::Meta));
            i = e;
            continue;
        }
        if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_alphabetic() || c == '/') {
            let name_start = i + 1 + usize::from(rest[1..].starts_with('/'));
            let name_end = name_start + code[name_start..].find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | ':' | '_' | '.'))).unwrap_or(code.len() - name_start);
            out.push((name_start..name_end, Tok::Tag));
            // Attributes up to `>`.
            let end = code[name_end..].find('>').map_or(code.len(), |k| name_end + k);
            let mut j = name_end;
            while j < end {
                let r = &code[j..end];
                let c = r.chars().next().unwrap_or(' ');
                if c == '"' || c == '\'' {
                    let e = r[1..].find(c).map_or(end, |k| j + 1 + k + 1);
                    out.push((j..e, Tok::String));
                    j = e;
                } else if is_ident_start(c) {
                    let e = j + r.find(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '-' | ':' | '_'))).unwrap_or(r.len());
                    out.push((j..e, Tok::Attr));
                    j = e;
                } else {
                    j += c.len_utf8();
                }
            }
            i = (end + 1).min(code.len()).max(i + 1);
            continue;
        }
        if rest.starts_with('&') {
            if let Some(k) = rest.find(';').filter(|&k| k <= 10 && rest[1..k].chars().all(|c| c.is_alphanumeric() || c == '#')) {
                out.push((i..i + k + 1, Tok::Meta));
                i += k + 1;
                continue;
            }
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans<'a>(lang: &str, code: &'a str) -> Vec<(&'a str, Tok)> {
        highlight(lang, code).into_iter().map(|(r, t)| (&code[r], t)).collect()
    }

    #[test]
    fn languages() {
        assert_eq!(
            spans("rust", "#[derive(Debug)]\nfn main() { let s = \"你好\"; println!(\"{s}\"); // 注释\n Vec::new(); 42 }"),
            [
                ("#[derive(Debug)]", Tok::Meta),
                ("fn", Tok::Keyword),
                ("main", Tok::Function),
                ("let", Tok::Keyword),
                ("\"你好\"", Tok::String),
                ("println", Tok::Meta),
                ("\"{s}\"", Tok::String),
                ("// 注释", Tok::Comment),
                ("Vec", Tok::Type),
                ("new", Tok::Function),
                ("42", Tok::Number),
            ]
        );
        assert_eq!(spans("py", "def f(x): return None  # c"), [("def", Tok::Keyword), ("f", Tok::Function), ("return", Tok::Keyword), ("None", Tok::Number), ("# c", Tok::Comment)]);
        assert_eq!(spans("json", "{\"a\": 1, \"b\": \"x\", \"c\": true}"), [("\"a\"", Tok::Attr), ("1", Tok::Number), ("\"b\"", Tok::Attr), ("\"x\"", Tok::String), ("\"c\"", Tok::Attr), ("true", Tok::Number)]);
        assert_eq!(spans("yaml", "title: 笔记 # c\ntags:\n  - a"), [("title", Tok::Attr), ("# c", Tok::Comment), ("tags", Tok::Attr)]);
        assert_eq!(spans("html", "<a href=\"x\">t</a>"), [("a", Tok::Tag), ("href", Tok::Attr), ("\"x\"", Tok::String), ("a", Tok::Tag)]);
        assert_eq!(spans("diff", "@@ -1 +1 @@\n-old\n+new\n same"), [("@@ -1 +1 @@", Tok::Meta), ("-old", Tok::Deleted), ("+new", Tok::Inserted)]);
        assert_eq!(spans("SQL", "SELECT a FROM t -- c"), [("SELECT", Tok::Keyword), ("FROM", Tok::Keyword), ("-- c", Tok::Comment)]);
        assert_eq!(spans("sh", "echo \"$HOME\" $USER # x"), [("echo", Tok::Keyword), ("\"$HOME\"", Tok::String), ("$USER", Tok::Variable), ("# x", Tok::Comment)]);
        assert!(highlight("", "fn x() {}").is_empty());
        assert!(highlight("klingon", "fn x() {}").is_empty());
    }

    #[test]
    fn unterminated_and_multibyte_input_never_panics() {
        for lang in ["rust", "swift", "py", "js", "c", "java", "go", "sh", "sql", "lua", "rb", "php", "tex", "json", "yaml", "toml", "html", "css", "diff"] {
            for code in ["\"abc", "/* 未完", "'", "<a href=\"", "#", "@", "$", "\\", "中文😀 \"引号\" 1.5e3 x.y", "a: \"b", "[x", "{ color: #fff; }"] {
                let spans = highlight(lang, code);
                let mut last = 0;
                for (r, _) in &spans {
                    assert!(r.start >= last && r.end <= code.len() && code.is_char_boundary(r.start) && code.is_char_boundary(r.end), "{lang} {code:?} {spans:?}");
                    last = r.end;
                }
            }
        }
    }
}
