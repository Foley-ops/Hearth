//! SQL dialect inventory (ADR-178): the machine-checked list of what still keeps the repository
//! layer on SQLite. A test scans the non-test Rust sources of `hearth-core` and `hearth-api` for
//! every SQLite-only construct and fails when a count rises above its recorded baseline, naming
//! the construct and the file. Baselines only go down: port a site, then lower the numbers here
//! and in `dialect-baseline.txt` (`UPDATE_DIALECT_BASELINE=1` rewrites the file).
//!
//! Constructs with a form both dialects read (upsert `ON CONFLICT DO NOTHING`, `IS NOT DISTINCT
//! FROM` for SQLite's null-safe `IS` before a parameter or a column, `COALESCE`) are already
//! rewritten; their baselines guard against regressions.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use regex::Regex;

/// One SQLite-only construct.
pub struct Construct {
    pub key: &'static str,
    /// Regex matched against each string literal.
    pub pattern: &'static str,
    /// Counted only in literals that read as SQL (the pattern alone also occurs in prose).
    pub sql_only: bool,
    /// A match whose first capture group is one of these words (any case) is not this construct.
    pub skip: &'static [&'static str],
    /// The Postgres equivalent, in one line.
    pub postgres: &'static str,
    /// Occurrences in non-test code when last recorded (the sum of `dialect-baseline.txt`).
    pub baseline: usize,
}

pub const CONSTRUCTS: &[Construct] = &[
    Construct {
        key: "insert_or",
        pattern: r"(?i)\bINSERT\s+OR\s+(?:IGNORE|REPLACE|ABORT|FAIL|ROLLBACK)\b|\bREPLACE\s+INTO\b",
        sql_only: false,
        skip: &[],
        postgres: "INSERT ... ON CONFLICT DO NOTHING / DO UPDATE (the import's OR IGNORE also skips NOT NULL and CHECK failures: port it with an explicit filter)",
        baseline: 1,
    },
    Construct {
        // SQLite's `IS` / `IS NOT` before a parameter or a column is a null-safe comparison;
        // Postgres reads `IS` only before NULL, TRUE, FALSE or DISTINCT FROM. Uppercase only:
        // the SQL here is uppercase, and lowercase "is" is everywhere in prose.
        key: "null_safe_is",
        pattern: r"\bIS\s+(?:NOT\s+)?([A-Za-z_?][\w.]*)",
        sql_only: false,
        skip: &["NULL", "DISTINCT", "TRUE", "FALSE"],
        postgres: "`IS ?` -> `IS NOT DISTINCT FROM $n`; `IS NOT ?` -> `IS DISTINCT FROM $n` (columns likewise; SQLite reads both since 3.39)",
        baseline: 0,
    },
    Construct {
        key: "ifnull",
        pattern: r"(?i)\bifnull\s*\(",
        sql_only: false,
        skip: &[],
        postgres: "COALESCE(a, b) (both)",
        baseline: 0,
    },
    Construct {
        key: "iif",
        pattern: r"(?i)\biif\s*\(",
        sql_only: false,
        skip: &[],
        postgres: "CASE WHEN ... THEN ... ELSE ... END (both)",
        baseline: 0,
    },
    Construct {
        key: "limit_all",
        pattern: r"(?i)\bLIMIT\s+-1\b",
        sql_only: false,
        skip: &[],
        postgres: "LIMIT ALL, or leave the LIMIT out",
        baseline: 0,
    },
    Construct {
        key: "begin_mode",
        pattern: r"(?i)\bBEGIN\s+(?:IMMEDIATE|EXCLUSIVE|DEFERRED)\b",
        sql_only: false,
        skip: &[],
        postgres: "BEGIN ISOLATION LEVEL ... / SELECT ... FOR UPDATE",
        baseline: 0,
    },
    Construct {
        key: "date_fn",
        pattern: r"(?i)\b(?:strftime|julianday|unixepoch|datetime)\s*\(|\b(?:date|time)\s*\(\s*'now'",
        sql_only: false,
        skip: &[],
        postgres: "to_char / now() / extract(epoch ...); or compute the time in Rust as the rest of the code does",
        baseline: 0,
    },
    Construct {
        key: "numbered_param",
        // `?{}` is a numbered placeholder built with `format!("?{}", n)`. (`?{name}` is left out:
        // in this code it is a regex's optional group, `(?:x)?{name}`, not SQL.)
        pattern: r"\?\d+|\?\{\}",
        sql_only: false,
        skip: &[],
        postgres: "$n (same number); db::dialect::to_postgres_placeholders does it mechanically",
        baseline: 344,
    },
    Construct {
        key: "bare_param",
        pattern: r"\?(?:[^0-9A-Za-z_{}:<]|$)",
        sql_only: true,
        skip: &[],
        postgres: "$n, numbered as SQLite numbers them (largest so far + 1); db::dialect::to_postgres_placeholders",
        baseline: 1510,
    },
    Construct {
        key: "json_fn",
        pattern: r"(?i)\bjson(?:_\w+)?\s*\(",
        sql_only: false,
        skip: &[],
        postgres: "jsonb operators: ->, ->>, #>>, jsonb_each / jsonb_array_elements, jsonb_build_object, jsonb_set",
        baseline: 16,
    },
    Construct {
        key: "group_concat",
        pattern: r"(?i)\bgroup_concat\s*\(",
        sql_only: false,
        skip: &[],
        postgres: "string_agg(x, sep)",
        baseline: 0,
    },
    Construct {
        key: "instr",
        pattern: r"(?i)\binstr\s*\(",
        sql_only: false,
        skip: &[],
        postgres: "strpos(haystack, needle)",
        baseline: 6,
    },
    Construct {
        key: "rowid",
        pattern: r"(?i)\b(?:rowid|_rowid_|last_insert_rowid)\b",
        sql_only: false,
        skip: &[],
        postgres: "an explicit identity column (or ORDER BY created_at, id); RETURNING for new keys",
        baseline: 31,
    },
    Construct {
        key: "like_case",
        // Uppercase only, so prose rarely matches; counted in fragments too (`"key NOT LIKE ..."`).
        pattern: r"\bLIKE\b",
        sql_only: false,
        skip: &[],
        postgres: "LIKE is case-sensitive on Postgres: ILIKE (or lower() on both sides) where SQLite's ASCII case folding is relied on",
        baseline: 13,
    },
    Construct {
        key: "pragma",
        pattern: r"(?i)\bPRAGMA\s",
        sql_only: false,
        skip: &[],
        postgres: "foreign_keys/defer_foreign_keys: SET CONSTRAINTS ALL DEFERRED (deferrable FKs); foreign_key_check: a NOT EXISTS query per FK",
        baseline: 6,
    },
    Construct {
        key: "sqlite_catalog",
        pattern: r"(?i)\b(?:sqlite_master|sqlite_schema|sqlite_sequence|pragma_\w+)\b",
        sql_only: false,
        skip: &[],
        postgres: "information_schema.tables / information_schema.columns (ORDER BY ordinal_position)",
        baseline: 7,
    },
    Construct {
        key: "vacuum_into",
        pattern: r"(?i)\bVACUUM\b",
        sql_only: false,
        skip: &[],
        postgres: "no equivalent: pg_dump for the server, the per-household export for a household",
        baseline: 1,
    },
    Construct {
        key: "attach",
        pattern: r"\b(?:ATTACH|DETACH)\b",
        sql_only: false,
        skip: &[],
        postgres: "no equivalent: restore reads the backup file through its own SQLite pool, or imports the per-household export",
        baseline: 2,
    },
];

/// A string literal's text and the line it starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Literal {
    pub line: usize,
    pub text: String,
}

/// What one Rust file holds outside its test code.
#[derive(Debug, Default)]
pub struct Scanned {
    /// String literals outside `#[cfg(test)]` / `#[test]` items.
    pub literals: Vec<Literal>,
    /// Modules declared as `#[cfg(test)] mod name;` (their files are test code).
    pub test_mods: Vec<String>,
}

const MARK: char = '\u{1}';

/// Split Rust source into code (comments dropped, each string literal replaced by one marker
/// character) and the literals with their byte offset in that code.
fn lex(src: &str) -> (String, Vec<(usize, Literal)>) {
    let s: Vec<char> = src.chars().collect();
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let (mut code, mut lits, mut line, mut i) = (String::with_capacity(src.len()), Vec::new(), 1usize, 0usize);
    while i < s.len() {
        let c = s[i];
        let next = s.get(i + 1).copied();
        let prev_ident = i > 0 && ident(s[i - 1]);
        if c == '\n' {
            line += 1;
            code.push(c);
            i += 1;
        } else if c == '/' && next == Some('/') {
            while i < s.len() && s[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 1;
            i += 2;
            while i < s.len() && depth > 0 {
                if s[i] == '\n' {
                    line += 1;
                }
                if s[i] == '/' && s.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if s[i] == '*' && s.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            code.push(' ');
        } else if !prev_ident && (c == 'r' || (c == 'b' && next == Some('r'))) && raw_start(&s, i).is_some() {
            let (hashes, mut j) = raw_start(&s, i).unwrap_or_default();
            let start = line;
            let mut text = String::new();
            while j < s.len() {
                if s[j] == '"' && (0..hashes).all(|k| s.get(j + 1 + k) == Some(&'#')) {
                    j += 1 + hashes;
                    break;
                }
                if s[j] == '\n' {
                    line += 1;
                }
                text.push(s[j]);
                j += 1;
            }
            lits.push((code.len(), Literal { line: start, text }));
            code.push(MARK);
            i = j;
        } else if c == '"' || (!prev_ident && c == 'b' && next == Some('"')) {
            let mut j = i + if c == 'b' { 2 } else { 1 };
            let start = line;
            let mut text = String::new();
            while j < s.len() && s[j] != '"' {
                if s[j] == '\\' {
                    text.push(s[j]);
                    j += 1;
                }
                if let Some(&x) = s.get(j) {
                    if x == '\n' {
                        line += 1;
                    }
                    text.push(x);
                }
                j += 1;
            }
            lits.push((code.len(), Literal { line: start, text }));
            code.push(MARK);
            i = j + 1;
        } else if c == '\'' && next == Some('\\') {
            // An escaped char literal: '\n', '\'', '\u{1F600}'.
            let mut j = i + 3;
            while j < s.len() && s[j] != '\'' {
                j += 1;
            }
            code.push(' ');
            i = j + 1;
        } else if c == '\'' && s.get(i + 2) == Some(&'\'') {
            code.push(' ');
            i += 3;
        } else {
            code.push(c);
            i += 1;
        }
    }
    (code, lits)
}

/// At `r"`, `r#"`, `br"`...: the number of `#`s and the index after the opening quote.
fn raw_start(s: &[char], i: usize) -> Option<(usize, usize)> {
    let mut j = i + if s[i] == 'b' { 2 } else { 1 };
    let mut hashes = 0;
    while s.get(j) == Some(&'#') {
        hashes += 1;
        j += 1;
    }
    (s.get(j) == Some(&'"')).then_some((hashes, j + 1))
}

/// The literals of `src` outside test items, and its `#[cfg(test)] mod x;` declarations.
pub fn scan_source(src: &str) -> Scanned {
    let (code, lits) = lex(src);
    let attr = Regex::new(r"#\[\s*(?:cfg\s*\(\s*(?:any\s*\(\s*)?test\b[^\]]*|test|tokio::test\b[^\]]*)\]")
        .expect("test attribute pattern");
    let mod_decl = Regex::new(r"^(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*;$").expect("mod pattern");
    let mut regions: Vec<(usize, usize)> = Vec::new();
    let mut test_mods = Vec::new();
    for m in attr.find_iter(&code) {
        if regions.iter().any(|&(a, b)| m.start() >= a && m.start() < b) {
            continue;
        }
        let start = skip_attrs(&code, m.end());
        let end = item_end(&code, start);
        if let Some(c) = mod_decl.captures(code[start..end].trim()) {
            test_mods.push(c[1].to_string());
        }
        regions.push((m.start(), end));
    }
    let literals = lits
        .into_iter()
        .filter(|(pos, _)| !regions.iter().any(|&(a, b)| *pos >= a && *pos < b))
        .map(|(_, l)| l)
        .collect();
    Scanned { literals, test_mods }
}

/// Skip whitespace and further `#[...]` attributes from `at`.
fn skip_attrs(code: &str, mut at: usize) -> usize {
    loop {
        let rest = &code[at..];
        let trimmed = rest.trim_start();
        at += rest.len() - trimmed.len();
        if !trimmed.starts_with("#[") {
            return at;
        }
        let mut depth = 0;
        for (k, ch) in trimmed.char_indices() {
            match ch {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        at += k + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        if depth != 0 {
            return code.len();
        }
    }
}

/// The end of the item starting at `start`: just past its `;`, or past the `}` matching its first
/// top-level `{`.
fn item_end(code: &str, start: usize) -> usize {
    let mut nest = 0i32;
    let mut braces = 0i32;
    for (k, ch) in code[start..].char_indices() {
        match ch {
            '(' | '[' if braces == 0 => nest += 1,
            ')' | ']' if braces == 0 => nest -= 1,
            ';' if braces == 0 && nest <= 0 => return start + k + 1,
            '{' => braces += 1,
            '}' => {
                braces -= 1;
                if braces == 0 {
                    return start + k + 1;
                }
            }
            _ => {}
        }
    }
    code.len()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Files that are test code by name: `tests.rs`, `*_tests.rs`, anything under a `tests/` folder.
fn test_file_by_name(p: &Path) -> bool {
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    name == "tests.rs" || name.ends_with("_tests.rs") || p.components().any(|c| c.as_os_str() == "tests")
}

/// The roots the inventory covers: the non-test sources of `hearth-core` and `hearth-api`.
pub fn roots() -> Vec<PathBuf> {
    let core = Path::new(env!("CARGO_MANIFEST_DIR"));
    vec![core.join("src"), core.join("../hearth-api/src")]
}

/// The workspace root, which inventory paths are relative to.
pub fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// (construct key, file relative to `base` with `/`) → occurrences in non-test code.
pub fn inventory(roots: &[PathBuf], base: &Path) -> BTreeMap<(String, String), usize> {
    let mut files = Vec::new();
    for r in roots {
        rust_files(r, &mut files);
    }
    let norm = |p: &Path| -> String {
        let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let b = std::fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
        p.strip_prefix(&b).unwrap_or(&p).to_string_lossy().replace('\\', "/")
    };
    let mut scanned = Vec::new();
    let mut excluded: BTreeSet<String> = BTreeSet::new();
    for f in &files {
        let s = scan_source(&std::fs::read_to_string(f).unwrap_or_default());
        let stem = f.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        let dir = f.parent().map(Path::to_path_buf).unwrap_or_default();
        let dir = if ["mod", "lib", "main"].contains(&stem.as_str()) { dir } else { dir.join(&stem) };
        for m in &s.test_mods {
            excluded.insert(norm(&dir.join(format!("{m}.rs"))));
            excluded.insert(format!("{}/", norm(&dir.join(m))));
        }
        scanned.push((norm(f), f.clone(), s));
    }
    let matcher = Matcher::new();
    let mut out = BTreeMap::new();
    for (rel, path, s) in scanned {
        let skip = test_file_by_name(&path)
            || rel.ends_with("db/dialect.rs")
            || excluded.contains(&rel)
            || excluded.iter().any(|e| e.ends_with('/') && rel.starts_with(e.as_str()));
        if skip {
            continue;
        }
        for lit in &s.literals {
            for (key, n) in matcher.count(&lit.text) {
                *out.entry((key.to_string(), rel.clone())).or_insert(0) += n;
            }
        }
    }
    out
}

/// The compiled construct patterns, and the test for "this literal reads as SQL".
pub struct Matcher {
    sql: Regex,
    pats: Vec<(&'static Construct, Regex)>,
}

impl Default for Matcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Matcher {
    pub fn new() -> Self {
        let sql = Regex::new(
            r"\b(?:SELECT|INSERT\s+INTO|UPDATE|DELETE\s+FROM|WHERE|VALUES|PRAGMA|ON\s+CONFLICT)\b|[=(,<>]\s*\?|\b(?:LIMIT|OFFSET|IS|IN|LIKE)\s+\(?\?",
        )
        .expect("sql pattern");
        let pats = CONSTRUCTS.iter().map(|c| (c, Regex::new(c.pattern).expect("construct pattern"))).collect();
        Matcher { sql, pats }
    }

    /// (construct key, occurrences) in one string literal, for each construct that occurs.
    pub fn count(&self, text: &str) -> Vec<(&'static str, usize)> {
        let is_sql = self.sql.is_match(text);
        let mut out = Vec::new();
        for (c, re) in &self.pats {
            if c.sql_only && !is_sql {
                continue;
            }
            let n = re
                .captures_iter(text)
                .filter(|m| {
                    let word = m.get(1).map(|g| g.as_str()).unwrap_or_default();
                    !c.skip.iter().any(|s| s.eq_ignore_ascii_case(word))
                })
                .count();
            if n > 0 {
                out.push((c.key, n));
            }
        }
        out
    }
}

/// Rewrite SQLite placeholders (`?`, `?N`) as Postgres `$N`, numbering a bare `?` the way SQLite
/// does (one more than the largest number assigned so far). Quoted text is left alone.
pub fn to_postgres_placeholders(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len() + 8);
    let mut largest = 0u32;
    let mut quote: Option<char> = None;
    let mut it = sql.chars().peekable();
    while let Some(c) = it.next() {
        if let Some(q) = quote {
            out.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                out.push(c);
            }
            '?' => {
                let mut digits = String::new();
                while let Some(&d) = it.peek() {
                    if !d.is_ascii_digit() {
                        break;
                    }
                    digits.push(d);
                    it.next();
                }
                let n = if digits.is_empty() { largest + 1 } else { digits.parse().unwrap_or(largest + 1) };
                largest = largest.max(n);
                out.push('$');
                out.push_str(&n.to_string());
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baseline_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("dialect-baseline.txt")
    }

    fn render(counts: &BTreeMap<(String, String), usize>) -> String {
        let mut s = String::from(
            "# SQLite-only SQL per construct and file (ADR-178). Generated by db::dialect's test with\n# UPDATE_DIALECT_BASELINE=1. Counts may only go down.\n",
        );
        for c in CONSTRUCTS {
            for ((k, f), n) in counts.iter().filter(|((k, _), _)| k == c.key) {
                s.push_str(&format!("{k}\t{n}\t{f}\n"));
            }
        }
        s
    }

    fn parse(text: &str) -> BTreeMap<(String, String), usize> {
        text.lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .filter_map(|l| {
                let mut p = l.trim_end_matches('\r').splitn(3, '\t');
                let (k, n, f) = (p.next()?, p.next()?.parse().ok()?, p.next()?);
                Some(((k.to_string(), f.to_string()), n))
            })
            .collect()
    }

    /// The SQLite-only SQL that keeps the repository layer off Postgres never grows.
    #[test]
    fn sqlite_only_sql_does_not_grow() {
        let counts = inventory(&roots(), &workspace());
        if std::env::var("UPDATE_DIALECT_BASELINE").is_ok() {
            std::fs::write(baseline_path(), render(&counts)).unwrap();
        }
        let recorded = parse(&std::fs::read_to_string(baseline_path()).expect("dialect-baseline.txt"));
        let mut problems = Vec::new();
        for c in CONSTRUCTS {
            let mine = |m: &BTreeMap<(String, String), usize>| -> usize {
                m.iter().filter(|((k, _), _)| k == c.key).map(|(_, n)| n).sum()
            };
            for ((_, file), n) in counts.iter().filter(|((k, _), _)| k == c.key) {
                let was = recorded.get(&(c.key.to_string(), file.clone())).copied().unwrap_or(0);
                if *n > was {
                    problems.push(format!(
                        "{}: {file} has {n}, baseline {was}. Use the portable form or port it (Postgres: {})",
                        c.key, c.postgres
                    ));
                }
            }
            let total = mine(&counts);
            if total > c.baseline {
                problems.push(format!("{}: {total} in all, baseline {}", c.key, c.baseline));
            }
            if mine(&recorded) != c.baseline {
                problems.push(format!(
                    "{}: dialect-baseline.txt sums to {} but CONSTRUCTS says {}",
                    c.key,
                    mine(&recorded),
                    c.baseline
                ));
            }
        }
        for (k, _) in recorded.keys() {
            if !CONSTRUCTS.iter().any(|c| c.key == k) {
                problems.push(format!("dialect-baseline.txt names an unknown construct {k}"));
            }
        }
        assert!(problems.is_empty(), "SQLite-only SQL (ADR-178):\n{}", problems.join("\n"));
    }

    /// The scan sees real non-test sites and nothing from test code.
    #[test]
    fn inventory_skips_test_code() {
        let counts = inventory(&roots(), &workspace());
        let has = |k: &str, f: &str| counts.keys().any(|(kk, ff)| kk == k && ff.ends_with(f));
        assert!(has("insert_or", "hearth-core/src/export/mod.rs"));
        assert!(has("vacuum_into", "hearth-core/src/backup/mod.rs"));
        assert!(has("json_fn", "hearth-core/src/plugins/query.rs"));
        for (_, f) in counts.keys() {
            assert!(!f.contains("/tests") && !f.ends_with("_tests.rs"), "{f}");
            assert!(!f.ends_with("hearth-api/src/isolation.rs"), "{f} is #[cfg(test)]");
            assert!(!f.ends_with("hearth-core/src/db/migration_tests.rs"), "{f}");
        }
        // group_concat is only used by tests.
        assert!(!counts.keys().any(|(k, _)| k == "group_concat"));
    }

    #[test]
    fn scanner_rules() {
        let src = r##"
// INSERT OR IGNORE in a comment
/* and "SELECT rowid" /* nested */ in a block */
const A: &str = "INSERT OR IGNORE INTO t VALUES (?, \"q\")";
const B: &str = r#"SELECT json_extract(x, '$.a') FROM t WHERE a=?1"#;
fn f<'a>(c: char, d: &'a str) -> bool { c == '"' || c == '\'' || d.is_empty() }
#[cfg(test)]
mod tests {
    const C: &str = "SELECT rowid FROM t";
}
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
#[tokio::test]
async fn t() { let _ = "PRAGMA foreign_keys"; }
const D: &str = "after";
"##;
        let s = scan_source(src);
        let texts: Vec<&str> = s.literals.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            texts,
            vec![
                r#"INSERT OR IGNORE INTO t VALUES (?, \"q\")"#,
                "SELECT json_extract(x, '$.a') FROM t WHERE a=?1",
                "after"
            ]
        );
        assert_eq!(s.literals[0].line, 4);
        assert_eq!(s.test_mods, vec!["testkit".to_string()]);
    }

    /// What each tricky construct counts and does not count.
    #[test]
    fn matcher_rules() {
        let m = Matcher::new();
        let get = |text: &str, key: &str| m.count(text).into_iter().find(|(k, _)| *k == key).map_or(0, |(_, n)| n);
        // Null-safe IS before a parameter or a column counts; before NULL, TRUE, FALSE or
        // DISTINCT FROM it does not.
        assert_eq!(get("WHERE a IS ? AND b IS NOT ?2", "null_safe_is"), 2);
        assert_eq!(get("WHERE t.household_id IS excluded.household_id", "null_safe_is"), 1);
        assert_eq!(
            get(
                "WHERE a IS NULL AND b IS NOT NULL AND c IS NOT DISTINCT FROM ? AND d IS TRUE AND e IS false",
                "null_safe_is"
            ),
            0
        );
        assert_eq!(get("this is the way it is", "null_safe_is"), 0);
        // LIKE counts in a WHERE fragment that does not read as SQL on its own.
        assert_eq!(get("key NOT LIKE 'a:%' AND key NOT LIKE 'b:%'", "like_case"), 2);
        // A format-built `?{}` is a numbered placeholder, not a bare one.
        assert_eq!(get("?{}", "numbered_param"), 1);
        assert_eq!(get("\"{col}\" {cmp} ?{}", "numbered_param"), 1);
        assert_eq!(get("WHERE a = ?{} AND b = ?", "numbered_param"), 1);
        assert_eq!(get("WHERE a = ?{} AND b = ?", "bare_param"), 1);
        assert_eq!(get("{x:?}", "bare_param") + get("{x:?}", "numbered_param"), 0);
    }

    #[test]
    fn placeholders_translate() {
        assert_eq!(to_postgres_placeholders("a=? AND b=? AND c='?'"), "a=$1 AND b=$2 AND c='?'");
        assert_eq!(to_postgres_placeholders("x=?1 OR y=?1 AND z=?2"), "x=$1 OR y=$1 AND z=$2");
        assert_eq!(to_postgres_placeholders("?3, ?, \"we?rd\""), "$3, $4, \"we?rd\"");
        assert_eq!(
            to_postgres_placeholders(crate::courses::ENROLL_SQL),
            "INSERT INTO enrollment (course_id, student_id) VALUES ($1,$2) ON CONFLICT DO NOTHING"
        );
    }

    /// The bundled SQLite reads the common forms the rewrites use.
    #[tokio::test]
    async fn sqlite_reads_the_common_forms() {
        let pool = crate::db::open_in_memory().await.unwrap();
        let v: String = sqlx::query_scalar("SELECT sqlite_version()").fetch_one(&pool).await.unwrap();
        let parts: Vec<u32> = v.split('.').filter_map(|p| p.parse().ok()).collect();
        assert!(parts.as_slice() >= [3, 39].as_slice(), "SQLite {v}: IS NOT DISTINCT FROM needs 3.39");
        let same: i64 = sqlx::query_scalar("SELECT NULL IS NOT DISTINCT FROM ?")
            .bind(Option::<String>::None)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(same, 1);
        sqlx::query("CREATE TEMP TABLE t (a TEXT PRIMARY KEY)").execute(&pool).await.unwrap();
        for want in [1, 0] {
            let n = sqlx::query("INSERT INTO t (a) VALUES (?) ON CONFLICT DO NOTHING")
                .bind("x")
                .execute(&pool)
                .await
                .unwrap()
                .rows_affected();
            assert_eq!(n, want);
        }
    }

    /// sqlx's SQLite driver binds `$n` by its number (not by order of appearance), so `$n` is a
    /// placeholder form both dialects read (ADR-178, the placeholder step).
    #[tokio::test]
    async fn sqlite_binds_dollar_placeholders_by_number() {
        let pool = crate::db::open_in_memory().await.unwrap();
        let s: String = sqlx::query_scalar("SELECT $2 || $1 || $2").bind("a").bind("b").fetch_one(&pool).await.unwrap();
        assert_eq!(s, "bab");
    }

    /// The rewritten statements, with `$n` placeholders, on a real Postgres. Runs only with
    /// `--features postgres` and `HEARTH_PG_URL` (CI's Postgres service).
    #[cfg(feature = "postgres")]
    #[tokio::test]
    async fn rewritten_statements_run_on_postgres() {
        use sqlx::postgres::PgPoolOptions;
        let Ok(url) = std::env::var("HEARTH_PG_URL") else { return };
        // One connection, so the session settings below hold for every statement.
        let pool = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        sqlx::raw_sql(
            "DROP SCHEMA IF EXISTS hearth_dialect CASCADE; CREATE SCHEMA hearth_dialect; SET search_path TO hearth_dialect;",
        )
        .execute(&pool)
        .await
        .unwrap();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations-postgres");
        for (name, _) in super::super::postgres::sqlite_migrations() {
            let sql = std::fs::read_to_string(dir.join(&name)).unwrap();
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql)).execute(&pool).await.unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        // These rows stand alone: foreign keys (system triggers) are off for this session.
        sqlx::raw_sql("SET session_replication_role = replica").execute(&pool).await.unwrap();
        let pg = |sql: &str| sqlx::AssertSqlSafe(to_postgres_placeholders(sql));
        let now = "2026-11-15T12:00:00Z";
        for (try_no, want) in [(1, 1u64), (2, 0)] {
            let n = sqlx::query(pg(crate::courses::ENROLL_SQL))
                .bind("c1")
                .bind("s1")
                .execute(&pool)
                .await
                .unwrap()
                .rows_affected();
            assert_eq!(n, want, "enrollment");
            let n = sqlx::query(pg(crate::library::ADD_TO_COURSE_SQL))
                .bind("c1")
                .bind("r1")
                .bind(now)
                .execute(&pool)
                .await
                .unwrap()
                .rows_affected();
            assert_eq!(n, want, "course_resource");
            let n = sqlx::query(pg(crate::programs::follow::FOLLOW_SQL))
                .bind("w1")
                .bind("h1")
                .execute(&pool)
                .await
                .unwrap()
                .rows_affected();
            assert_eq!(n, want, "program_window_follow");
            // A new id each time: the (block, occurrence, kind) key is what makes it a repeat.
            let n = sqlx::query(pg(crate::templates::place::CANCEL_OCCURRENCE_SQL))
                .bind(format!("x{try_no}"))
                .bind("b1")
                .bind("2026-11-16T15:00:00Z")
                .execute(&pool)
                .await
                .unwrap()
                .rows_affected();
            assert_eq!(n, want, "block_exception");
            let n = sqlx::query(pg(crate::grading::transcript::SEED_ENTRY_SQL))
                .bind(format!("t{try_no}"))
                .bind("h1")
                .bind("s1")
                .bind("c1")
                .bind("2026-2027")
                .bind(Option::<String>::None)
                .bind("Math")
                .bind("")
                .bind(now)
                .execute(&pool)
                .await
                .unwrap()
                .rows_affected();
            assert_eq!(n, want, "transcript_entry");
        }
        // S364: a subject with an area, written and changed with the `$N` statements.
        let n = sqlx::query(pg(crate::courses::SUBJECT_INSERT_SQL))
            .bind("sub1")
            .bind("h1")
            .bind("Mathematics")
            .bind("[\"mathematics\"]")
            .bind(Some("mathematics"))
            .execute(&pool)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(n, 1, "subject insert");
        let update = |area: Option<&'static str>| {
            sqlx::query(pg(crate::courses::SUBJECT_UPDATE_SQL))
                .bind("Math")
                .bind("[]")
                .bind(area)
                .bind("sub1")
                .bind("h1")
        };
        assert_eq!(update(Some("science")).execute(&pool).await.unwrap().rows_affected(), 1, "subject update");
        assert!(update(Some("math")).execute(&pool).await.is_err(), "the area CHECK holds on Postgres");
        assert_eq!(update(None).execute(&pool).await.unwrap().rows_affected(), 1, "subject area cleared");
        let area: Option<String> =
            sqlx::query_scalar("SELECT area FROM subject WHERE id='sub1'").fetch_one(&pool).await.unwrap();
        assert_eq!(area, None);
        // S368: a course and transcript lines with the record fields, written with the `$N` statements.
        let course = |sql: &'static str| {
            sqlx::query(pg(sql))
                .bind("c2")
                .bind("h1")
                .bind(Some("sub1"))
                .bind("Chemistry")
                .bind(Option::<String>::None)
                .bind("points")
                .bind("{}")
                .bind(Option::<String>::None)
                .bind(now)
                .bind(now)
                .bind(1i64)
                .bind(Some("honors"))
                .bind("Atoms.")
                .bind("Unit 1")
                .bind("Zumdahl")
        };
        assert_eq!(course(crate::courses::COURSE_INSERT_SQL).execute(&pool).await.unwrap().rows_affected(), 1);
        let n = sqlx::query(pg(crate::courses::COURSE_UPDATE_SQL))
            .bind(Some("sub1"))
            .bind("Chemistry I")
            .bind(Option::<String>::None)
            .bind("points")
            .bind("{}")
            .bind(Option::<String>::None)
            .bind(now)
            .bind(0i64)
            .bind(Option::<String>::None)
            .bind("Atoms.")
            .bind("")
            .bind("Zumdahl")
            .bind("c2")
            .bind("h1")
            .execute(&pool)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(n, 1, "course update");
        let n = sqlx::query(pg(crate::grading::transcript::SEED_RECORD_SQL))
            .bind(Some("science"))
            .bind(Some("honors"))
            .bind(1i64)
            .bind("Atoms.")
            .bind("Unit 1")
            .bind("Zumdahl")
            .bind("t1")
            .execute(&pool)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(n, 1, "fill copies the course's record fields");
        let (completed, level): (i64, Option<String>) =
            sqlx::query_as("SELECT completed, level FROM transcript_entry WHERE id='t1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((completed, level.as_deref()), (0, Some("honors")));
        let n = sqlx::query(pg(crate::grading::transcript::INSERT_ENTRY_SQL))
            .bind("t3")
            .bind("h1")
            .bind("s1")
            .bind("2024–25")
            .bind(Option::<String>::None)
            .bind("Algebra I")
            .bind("A")
            .bind(1.5f64)
            .bind("")
            .bind(now)
            .bind(Some("mathematics"))
            .bind(Option::<String>::None)
            .bind(Some("coop"))
            .bind("Hill Co-op")
            .bind(1i64)
            .bind(1i64)
            .bind(0i64)
            .bind(0i64)
            .bind("")
            .bind("")
            .bind("")
            .execute(&pool)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(n, 1, "past course insert");
        let update = |area: &'static str| {
            sqlx::query(pg(crate::grading::transcript::UPDATE_ENTRY_SQL))
                .bind("2024–25")
                .bind(Option::<String>::None)
                .bind("Algebra I")
                .bind("A")
                .bind(1.5f64)
                .bind("")
                .bind(Some(area))
                .bind(Some("honors"))
                .bind(Some("home"))
                .bind("")
                .bind(1i64)
                .bind(1i64)
                .bind(1i64)
                .bind(0i64)
                .bind("d")
                .bind("s")
                .bind("m")
                .bind("t3")
                .bind("h1")
                .bind("s1")
        };
        assert_eq!(update("mathematics").execute(&pool).await.unwrap().rows_affected(), 1, "line update");
        assert!(update("math").execute(&pool).await.is_err(), "the line area CHECK holds on Postgres");
        let credits: f64 =
            sqlx::query_scalar("SELECT credits FROM transcript_entry WHERE id='t3'").fetch_one(&pool).await.unwrap();
        assert_eq!(credits, 1.5);
        let found: Option<String> = sqlx::query_scalar(pg(crate::compliance::evaluate::TASK_EXISTS_SQL))
            .bind("h1")
            .bind("req1")
            .bind(Option::<String>::None)
            .fetch_optional(&pool)
            .await
            .unwrap();
        assert_eq!(found, None);
        // S376: a requirement row and "counts toward" links written with the `$N` statements; the
        // partial unique indexes make a repeated link of each kind a no-op on Postgres too.
        let row = |units: f64| {
            sqlx::query(pg(crate::college::INSERT_ROW_SQL))
                .bind(format!("rq{units}"))
                .bind("h1")
                .bind("tg1")
                .bind("area")
                .bind(Some("english"))
                .bind(0i64)
                .bind("")
                .bind(Some(units))
                .bind(Option::<f64>::None)
                .bind(Option::<String>::None)
                .bind(0i64)
                .bind("")
                .bind(Option::<String>::None)
                .bind(Option::<String>::None)
                .bind(0i64)
        };
        assert_eq!(row(4.0).execute(&pool).await.unwrap().rows_affected(), 1, "requirement insert");
        assert!(row(8.5).execute(&pool).await.is_err(), "the units CHECK holds on Postgres");
        for (kind, ids) in [
            ("course", [Some("c1"), None, None]),
            ("line", [None, Some("t3"), None]),
            ("result", [None, None, Some("r1")]),
        ] {
            for (try_no, want) in [(1, 1u64), (2, 0)] {
                let n = sqlx::query(pg(crate::college::INSERT_LINK_SQL))
                    .bind(format!("{kind}{try_no}"))
                    .bind("h1")
                    .bind("rq4")
                    .bind(ids[0])
                    .bind(ids[1])
                    .bind(ids[2])
                    .execute(&pool)
                    .await
                    .unwrap()
                    .rows_affected();
                assert_eq!(n, want, "college_link {kind}");
            }
        }
        // S383: a child's goals, saved twice, are one row holding the second save.
        for text in ["Somewhere with a robotics team", "Not sure yet"] {
            let n = sqlx::query(pg(crate::goals::SET_SQL))
                .bind("s1")
                .bind("h1")
                .bind(text)
                .bind("A trade")
                .bind(now)
                .execute(&pool)
                .await
                .unwrap()
                .rows_affected();
            assert_eq!(n, 1, "student_goal upsert");
        }
        let goal: (String, String, String, String) =
            sqlx::query_as(pg(crate::goals::GET_SQL)).bind("s1").bind("h1").fetch_one(&pool).await.unwrap();
        assert_eq!((goal.1.as_str(), goal.2.as_str()), ("Not sure yet", "A trade"));
        sqlx::raw_sql("DROP SCHEMA hearth_dialect CASCADE").execute(&pool).await.unwrap();
    }
}
