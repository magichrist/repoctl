//! Filesystem scanning, exclusion matching, and file classification.
//!
//! Paths produced here are always normalized, repository-relative POSIX strings.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use regex::Regex;

use crate::config::load::symlink_inside_root;
use crate::config::schema::Config;
use crate::error::Result;
use crate::model::{Classification, FileClass, Language};

const BINARY_SAMPLE_BYTES: usize = 8192;
const MAX_NON_TEXT_RATIO: f64 = 0.30;

/// Recursively classify all non-excluded, non-binary files under `root`.
pub fn scan(root: &Path, config: &Config) -> Result<Vec<Classification>> {
    let root_rules = IgnoreRules::from_lines(&read_gitignore(root));
    let mut rules = Vec::new();
    if !root_rules.is_empty() {
        rules.push((String::new(), root_rules));
    }

    let mut results = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new(), rules)];

    while let Some((dir, rel_dir, dir_rules)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());

        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            let path = entry.path();
            let rel = if rel_dir.is_empty() {
                name.clone()
            } else {
                format!("{rel_dir}/{name}")
            };

            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() && (!symlink_inside_root(root, &path) || path.is_dir()) {
                continue;
            }

            if file_type.is_dir() || (!file_type.is_symlink() && path.is_dir()) {
                if is_excluded(&rel, config) || is_gitignored(&rel, true, &dir_rules) {
                    continue;
                }
                let mut child_rules = dir_rules.clone();
                let nested = IgnoreRules::from_lines(&read_gitignore_at(&path));
                if !nested.is_empty() {
                    child_rules.push((rel.clone(), nested));
                }
                stack.push((path, rel, child_rules));
                continue;
            }

            if !file_type.is_file() && !file_type.is_symlink() {
                continue;
            }
            if is_excluded(&rel, config) || is_gitignored(&rel, false, &dir_rules) {
                continue;
            }
            classify_file(&path, &rel, config, &mut results);
        }
    }

    results.sort_by(|a, b| a.path.cmp(&b.path));
    results.dedup_by(|a, b| a.path == b.path);
    Ok(results)
}

/// Whether a normalized relative path matches `paths.exclude` (or `.git`).
pub fn is_excluded(rel: &str, config: &Config) -> bool {
    let rel = normalize_rel(rel);
    if rel.is_empty() {
        return false;
    }
    if rel.split('/').any(|segment| segment == ".git") {
        return true;
    }
    config
        .paths
        .exclude
        .iter()
        .any(|pattern| matches_exclude(pattern, &rel))
}

/// Cleaned, non-comment pattern lines from the root `.gitignore`.
pub fn read_gitignore(root: &Path) -> Vec<String> {
    read_gitignore_at(&root.join(".gitignore"))
}

fn read_gitignore_at(path: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .map(|line| line.trim_end_matches('\r').trim_end())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// True when a byte slice contains a NUL byte or a high ratio of non-text bytes.
pub fn is_binary(content: &[u8]) -> bool {
    let sample = &content[..content.len().min(BINARY_SAMPLE_BYTES)];
    if sample.contains(&0) {
        return true;
    }
    if sample.is_empty() {
        return false;
    }
    let non_text = sample.iter().filter(|&&b| is_non_text_byte(b)).count();
    (non_text as f64 / sample.len() as f64) > MAX_NON_TEXT_RATIO
}

/// Validate a user-supplied exclude or ignore pattern.
pub(crate) fn valid_exclude_pattern(pattern: &str) -> bool {
    let cleaned = pattern
        .trim()
        .trim_start_matches("./")
        .trim_end_matches('/');
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." || cleaned.contains('\0') {
        return false;
    }
    !has_unclosed_character_class(cleaned) && glob_to_regex(cleaned).is_ok()
}

fn has_unclosed_character_class(pattern: &str) -> bool {
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' {
            i += 2;
            continue;
        }
        if chars[i] == '[' {
            i += 1;
            if i < chars.len() && matches!(chars[i], '!' | '^') {
                i += 1;
            }
            if i < chars.len() && chars[i] == ']' {
                i += 1;
            }
            while i < chars.len() && chars[i] != ']' {
                i += 1;
            }
            if i >= chars.len() {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn normalize_rel(rel: &str) -> String {
    rel.replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_string()
}

fn matches_exclude(pattern: &str, rel: &str) -> bool {
    let pattern = normalize_rel(pattern);
    if pattern.is_empty() {
        return false;
    }
    if rel == pattern || rel.starts_with(&format!("{pattern}/")) {
        return true;
    }
    if rel.split('/').any(|seg| seg == pattern) {
        return true;
    }
    let regex_source = if pattern.contains('/') {
        format!("^{}(?:/.*)?$", glob_body(&pattern))
    } else {
        format!("^(?:.*/)?{}(?:/.*)?$", glob_body(&pattern))
    };
    Regex::new(&regex_source)
        .map(|re| re.is_match(rel))
        .unwrap_or(false)
}

fn classify_file(path: &Path, rel: &str, config: &Config, out: &mut Vec<Classification>) {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let lower_rel = rel.to_ascii_lowercase();
    let segments: Vec<&str> = lower_rel.split('/').collect();

    let (class, reason) = if segments
        .iter()
        .any(|&s| matches!(s, "vendor" | "third_party" | "3rdparty"))
    {
        (FileClass::Vendored, "vendored path")
    } else if is_build_output(&name, ext.as_deref()) {
        (FileClass::BuildOutput, "compiled artifact extension")
    } else if is_generated_path(&name, &segments) {
        (FileClass::Generated, "generated path or filename")
    } else if is_example_or_fixture(&segments) {
        (FileClass::ExampleOrFixture, "example or fixture path")
    } else if is_test_path(&name, &segments) {
        (FileClass::Test, "test path or filename")
    } else if is_configuration(&name, ext.as_deref()) {
        (FileClass::Configuration, "configuration file")
    } else if ext.as_deref().and_then(Language::from_extension).is_some() {
        (FileClass::ApplicationSource, "source extension")
    } else {
        (FileClass::Unknown, "unclassified file")
    };

    let content = read_sample(path);
    let generated_by_path = class == FileClass::Generated;
    if !generated_by_path && config.detection.classify_generated && has_generated_header(&content) {
        out.push(Classification {
            path: rel.to_string(),
            class: FileClass::Generated,
            language: ext.as_deref().and_then(Language::from_extension),
            reason: "generated file header".to_string(),
        });
        return;
    }

    if class != FileClass::BuildOutput && is_binary(&content) {
        return;
    }

    out.push(Classification {
        path: rel.to_string(),
        class,
        language: ext.as_deref().and_then(Language::from_extension),
        reason: reason.to_string(),
    });
}

fn read_sample(path: &Path) -> Vec<u8> {
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    let mut buf = vec![0u8; BINARY_SAMPLE_BYTES];
    let n = file.read(&mut buf).unwrap_or(0);
    buf.truncate(n);
    buf
}

fn is_non_text_byte(b: u8) -> bool {
    (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C)) || b == 0x7F
}

fn has_generated_header(content: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&content[..content.len().min(1024)]);
    text.lines().take(10).any(|line| {
        let trimmed = line.trim_start();
        let lower = trimmed.to_ascii_lowercase();
        lower.starts_with("// generated by") || lower.starts_with("# generated by")
    })
}

fn is_build_output(name: &str, ext: Option<&str>) -> bool {
    if name.ends_with(".js.map") {
        return true;
    }
    matches!(
        ext,
        Some("o" | "so" | "dylib" | "dll" | "exe" | "wasm" | "pyc" | "pyo" | "class")
    )
}

fn is_generated_path(name: &str, segments: &[&str]) -> bool {
    if segments
        .iter()
        .any(|&s| matches!(s, "dist" | "build" | "target" | "node_modules"))
    {
        return true;
    }
    name.contains(".generated.")
        || name.ends_with(".pb.rs")
        || name.ends_with("_pb2.py")
        || name.ends_with(".min.js")
}

fn is_example_or_fixture(segments: &[&str]) -> bool {
    segments.iter().any(|&s| {
        matches!(
            s,
            "examples" | "example" | "fixtures" | "fixture" | "sample" | "samples"
        )
    })
}

fn is_test_path(name: &str, segments: &[&str]) -> bool {
    if segments
        .iter()
        .any(|&s| matches!(s, "tests" | "test" | "__tests__") || s.contains("#[cfg(test)]"))
    {
        return true;
    }
    if name == "tests.rs" {
        return true;
    }
    if name.ends_with("_test.py") || (name.starts_with("test_") && name.ends_with(".py")) {
        return true;
    }
    name.contains(".test.") || name.contains(".spec.")
}

fn is_configuration(name: &str, ext: Option<&str>) -> bool {
    if matches!(
        ext,
        Some("yaml" | "yml" | "json" | "toml" | "ini" | "cfg" | "lock")
    ) {
        return true;
    }
    name.starts_with('.') || name == "pipfile"
}

// ---------------------------------------------------------------------------
// .gitignore matching
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct IgnoreRule {
    negated: bool,
    dir_only: bool,
    regex: Regex,
}

#[derive(Clone, Debug, Default)]
struct IgnoreRules(Vec<IgnoreRule>);

impl IgnoreRules {
    fn from_lines(lines: &[String]) -> Self {
        Self(
            lines
                .iter()
                .filter_map(|line| parse_ignore_line(line))
                .collect(),
        )
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn matches(&self, rel: &str, is_dir: bool) -> Option<bool> {
        let mut ignored = None;
        for rule in &self.0 {
            if rule.dir_only && !is_dir {
                continue;
            }
            if rule.regex.is_match(rel) {
                ignored = Some(!rule.negated);
            }
        }
        ignored
    }
}

fn parse_ignore_line(line: &str) -> Option<IgnoreRule> {
    let mut line = line.trim_end_matches('\r').trim_end();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let negated = if let Some(rest) = line.strip_prefix('!') {
        line = rest;
        true
    } else {
        false
    };
    if line.starts_with("\\!") || line.starts_with("\\#") {
        line = &line[1..];
    }
    let dir_only = if let Some(rest) = line.strip_suffix('/') {
        line = rest;
        true
    } else {
        false
    };
    let mut anchored = false;
    if let Some(rest) = line.strip_prefix('/') {
        line = rest;
        anchored = true;
    }
    if let Some(rest) = line.strip_prefix("**/") {
        line = rest;
        anchored = false;
    } else if line.contains('/') {
        anchored = true;
    }
    if line.is_empty() {
        return None;
    }
    let source = if anchored {
        format!("^{}(?:/.*)?$", glob_body(line))
    } else {
        format!("^(?:.*/)?{}(?:/.*)?$", glob_body(line))
    };
    let regex = Regex::new(&source).ok()?;
    Some(IgnoreRule {
        negated,
        dir_only,
        regex,
    })
}

/// Whether a repository-relative path is ignored by root or nested `.gitignore`
/// files under `root`. Supports negation patterns (`!`) in later rules.
pub fn is_gitignored_path(root: &Path, rel: &str, is_dir: bool) -> bool {
    let rel = normalize_rel(rel);
    if rel.is_empty() {
        return false;
    }
    let mut rules = Vec::new();
    let root_rules = IgnoreRules::from_lines(&read_gitignore(root));
    if !root_rules.is_empty() {
        rules.push((String::new(), root_rules));
    }
    let mut dir = root.to_path_buf();
    let mut prefix = String::new();
    let segments: Vec<&str> = rel.split('/').collect();
    for seg in segments.iter().take(segments.len().saturating_sub(1)) {
        dir.push(seg);
        prefix = if prefix.is_empty() {
            (*seg).to_string()
        } else {
            format!("{prefix}/{seg}")
        };
        let nested = IgnoreRules::from_lines(&read_gitignore(&dir));
        if !nested.is_empty() {
            rules.push((prefix.clone(), nested));
        }
    }
    is_gitignored(&rel, is_dir, &rules)
}

fn is_gitignored(rel: &str, is_dir: bool, rules: &[(String, IgnoreRules)]) -> bool {
    let mut ignored = false;
    for (base, set) in rules {
        let sub_rel = if base.is_empty() {
            rel.to_string()
        } else {
            match rel.strip_prefix(&format!("{base}/")) {
                Some(rest) => rest.to_string(),
                None => continue,
            }
        };
        if let Some(result) = set.matches(&sub_rel, is_dir) {
            ignored = result;
        }
    }
    ignored
}

/// Translate a gitignore/glob pattern into a regex body (without anchors).
pub(crate) fn glob_body(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' => {
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    i += 2;
                    if i < chars.len() && chars[i] == '/' {
                        out.push_str("(?:.*/)?");
                        i += 1;
                    } else {
                        out.push_str(".*");
                    }
                } else {
                    out.push_str("[^/]*");
                    i += 1;
                }
            }
            '?' => {
                out.push_str("[^/]");
                i += 1;
            }
            '[' => {
                let start = i;
                i += 1;
                if i < chars.len() && matches!(chars[i], '!' | '^') {
                    i += 1;
                }
                if i < chars.len() && chars[i] == ']' {
                    i += 1;
                }
                while i < chars.len() && chars[i] != ']' {
                    i += 1;
                }
                if i >= chars.len() {
                    // Unterminated character class: treat literally.
                    out.push_str(&regex::escape(&chars[start..].iter().collect::<String>()));
                    break;
                }
                let mut class: String = chars[start + 1..i].iter().collect();
                if class.starts_with('!') {
                    class.replace_range(0..1, "^");
                }
                class = class.replace('\\', "\\\\");
                out.push('[');
                out.push_str(&class);
                out.push(']');
                i += 1;
            }
            other => {
                out.push_str(&regex::escape(&other.to_string()));
                i += 1;
            }
        }
    }
    out
}

pub(crate) fn glob_to_regex(pattern: &str) -> std::result::Result<Regex, String> {
    let source = format!("^{}$", glob_body(pattern));
    Regex::new(&source).map_err(|e| format!("invalid pattern '{pattern}': {e}"))
}
