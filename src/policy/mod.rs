//! Repository-specific policy checks.
//!
//! These checks complement language linters: they enforce repository structure,
//! architecture boundaries, executable invariants, and Git hygiene rather than
//! reimplementing generic syntax/style checks.

pub mod architecture;
pub mod git;
pub mod invariants;
pub mod structure;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::schema::{Config, Policies};
use crate::error::Severity;
use crate::model::{FileClass, Finding, Language, Project, RuleCategory};

/// Combine every policy check into a deterministic, deduplicated finding list.
pub fn collect(
    root: &Path,
    project: &Project,
    config: &Config,
    policies: &Policies,
    changed: Option<&[String]>,
) -> Vec<Finding> {
    let mut findings = Vec::new();

    for finding in structure::check(root, project, config, policies) {
        if in_changed_scope(&finding.path, changed) {
            findings.push(finding);
        }
    }
    // Architecture (dependency graph, boundaries) and required-path invariants
    // are whole-project checks; incremental mode filters only file-local checks.
    findings.extend(architecture::check(root, project, config, policies));
    findings.extend(invariants::check(root, project, config, policies, changed));

    let files = walk_files(root, config);
    let classes = classify_project(project);
    for (rel, abs) in &files {
        if !in_changed_scope(rel, changed) {
            continue;
        }
        if git::is_prohibited_path(rel, &policies.git) {
            findings.push(prohibited_path_finding(rel));
        } else if is_binary_extension(rel) && is_accidental_binary(rel) {
            findings.push(rule_finding(
                "KZN-GIT-002",
                rel,
                "Accidental binary file in source tree; move it to an assets directory",
                None,
            ));
        }
        if policies.git.reject_secrets || policies.security.secret_scan {
            if let Some(content) = read_text(abs) {
                findings.extend(git::scan_content_file(rel, &content, policies));
            }
        }
    }

    for finding in &mut findings {
        if finding.language.is_none() {
            finding.language = Language::from_extension(extension_of(&finding.path));
        }
        if finding.file_class.is_none() {
            finding.file_class = Some(
                classes
                    .get(&finding.path)
                    .copied()
                    .or_else(|| Some(infer_file_class(&finding.path)))
                    .unwrap_or(FileClass::Unknown),
            );
        }
    }

    dedup_findings(findings)
}

fn prohibited_path_finding(path: &str) -> Finding {
    let mut finding = rule_finding(
        "KZN-GIT-001",
        path,
        format!("Prohibited credential or private-key file '{path}' must not be tracked"),
        None,
    );
    finding.severity = Severity::Critical;
    finding.ineligible_for_baseline()
}

fn classify_project(project: &Project) -> HashMap<String, FileClass> {
    project
        .files
        .iter()
        .map(|c| (normalize_rel(&c.path), c.class))
        .collect()
}

/// Infer a conservative file class when a `Project` classification is absent.
pub(crate) fn infer_file_class(path: &str) -> FileClass {
    let p = normalize_rel(path);
    let lower = p.to_ascii_lowercase();
    if lower.ends_with(".min.js")
        || lower.ends_with(".min.css")
        || lower.contains(".generated.")
        || lower.ends_with("_pb2.py")
    {
        return FileClass::Generated;
    }
    if is_vendor_or_build_path(&p) {
        return FileClass::Vendored;
    }
    let segments: Vec<&str> = p.split('/').collect();
    if segments
        .iter()
        .any(|s| matches!(*s, "test" | "tests" | "spec" | "specs" | "__tests__"))
        || segments.last().is_some_and(|s| {
            s.starts_with("test_")
                || s.ends_with("_test.py")
                || s.ends_with(".test.js")
                || s.ends_with(".test.ts")
                || s.ends_with(".spec.js")
                || s.ends_with(".spec.ts")
        })
    {
        return FileClass::Test;
    }
    if segments
        .iter()
        .any(|s| matches!(*s, "example" | "examples" | "fixture" | "fixtures"))
        || segments.last().is_some_and(|s| s.starts_with("fixture_"))
    {
        return FileClass::ExampleOrFixture;
    }
    if segments.iter().any(|s| matches!(*s, ".repoctl" | "docs"))
        || matches!(
            segments.last().copied(),
            Some("Cargo.toml") | Some("package.json") | Some("pyproject.toml") | Some("Makefile")
        )
        || lower.ends_with(".yaml")
        || lower.ends_with(".yml")
        || lower.ends_with(".toml")
        || lower.ends_with(".json")
        || lower.ends_with(".md")
    {
        return FileClass::Configuration;
    }
    if Language::from_extension(extension_of(&p)).is_some() {
        return FileClass::ApplicationSource;
    }
    FileClass::Unknown
}

pub(crate) fn is_vendor_or_build_path(path: &str) -> bool {
    normalize_rel(path).split('/').any(|s| {
        matches!(
            s,
            "vendor"
                | "vendored"
                | "node_modules"
                | "target"
                | "dist"
                | "build"
                | "out"
                | "__pycache__"
                | ".venv"
                | "venv"
                | "generated"
        )
    })
}

pub(crate) fn is_size_excluded(
    path: &str,
    project: &Project,
    config: &Config,
    policies: &Policies,
) -> bool {
    let p = normalize_rel(path);
    if is_excluded_rel(&p, config) || is_vendor_or_build_path(&p) {
        return true;
    }
    let class = project
        .files
        .iter()
        .find(|c| normalize_rel(&c.path) == p)
        .map(|c| c.class)
        .unwrap_or_else(|| infer_file_class(&p));
    if matches!(
        class,
        FileClass::Generated
            | FileClass::Vendored
            | FileClass::BuildOutput
            | FileClass::ExampleOrFixture
    ) {
        return true;
    }
    policies
        .complexity
        .exclusions
        .iter()
        .any(|glob| path_matches_glob(glob, &p))
        || config
            .exceptions
            .iter()
            .chain(policies.exceptions.iter())
            .filter(|e| e.rule_id.starts_with("KZN-SRC-") || e.rule_id == "*")
            .any(|e| !is_expired(e.expires.as_deref()) && path_matches_glob(&e.path, &p))
}

/// Normalize a path to a repository-relative POSIX string.
pub(crate) fn normalize_rel(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string()
}

pub(crate) fn extension_of(path: &str) -> &str {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
}

pub(crate) fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Glob matching supporting `*`, `?`, `[...]`, and `**` (including `**/`).
pub fn glob_match(pattern: &str, path: &str) -> bool {
    let p: Vec<char> = normalize_rel(pattern).chars().collect();
    let s: Vec<char> = normalize_rel(path).chars().collect();
    let mut memo = vec![vec![None; s.len() + 1]; p.len() + 1];
    glob_match_impl(&p, &s, 0, 0, &mut memo)
}

fn glob_match_impl(
    p: &[char],
    s: &[char],
    pi: usize,
    si: usize,
    memo: &mut [Vec<Option<bool>>],
) -> bool {
    if let Some(cached) = memo[pi][si] {
        return cached;
    }
    let result = if pi == p.len() {
        si == s.len()
    } else {
        let remaining_len = p.len() - pi;
        // Trailing `**` or `/**` matches everything remaining.
        if (remaining_len == 2 && p[pi] == '*' && p[pi + 1] == '*')
            || (remaining_len == 3 && p[pi] == '/' && p[pi + 1] == '*' && p[pi + 2] == '*')
            || (remaining_len == 5
                && p[pi] == '*'
                && p[pi + 1] == '*'
                && p[pi + 2] == '/'
                && p[pi + 3] == '*'
                && p[pi + 4] == '*')
        {
            true
        } else if p[pi] == '*' && pi + 1 < p.len() && p[pi + 1] == '*' {
            if pi + 2 < p.len() && p[pi + 2] == '/' {
                // `**/` matches zero or more complete path segments.
                let zero = glob_match_impl(p, s, pi + 3, si, memo);
                zero || (si < s.len() && glob_match_impl(p, s, pi, si + 1, memo))
            } else {
                // Trailing `**` matches any characters.
                let zero = glob_match_impl(p, s, pi + 2, si, memo);
                zero || (si < s.len() && glob_match_impl(p, s, pi, si + 1, memo))
            }
        } else if p[pi] == '*' {
            let zero = glob_match_impl(p, s, pi + 1, si, memo);
            zero || (si < s.len() && s[si] != '/' && glob_match_impl(p, s, pi, si + 1, memo))
        } else if si == s.len() {
            false
        } else if p[pi] == '?' && s[si] != '/' {
            glob_match_impl(p, s, pi + 1, si + 1, memo)
        } else if p[pi] == '[' {
            if let Some(end) = (pi + 1..p.len()).find(|&i| p[i] == ']') {
                let negated = p[pi + 1] == '!' || p[pi + 1] == '^';
                let start = pi + 1 + usize::from(negated);
                let mut matched = false;
                let mut i = start;
                while i < end {
                    if i + 2 < end && p[i + 1] == '-' {
                        matched |= (p[i]..=p[i + 2]).contains(&s[si]);
                        i += 3;
                    } else {
                        matched |= p[i] == s[si];
                        i += 1;
                    }
                }
                if negated {
                    matched = !matched;
                }
                matched && s[si] != '/' && glob_match_impl(p, s, end + 1, si + 1, memo)
            } else {
                p[pi] == s[si] && glob_match_impl(p, s, pi + 1, si + 1, memo)
            }
        } else {
            p[pi] == s[si] && glob_match_impl(p, s, pi + 1, si + 1, memo)
        }
    };
    memo[pi][si] = Some(result);
    result
}

/// Match a path against a glob, or treat a plain path as a directory prefix.
pub fn path_matches_glob(pattern: &str, path: &str) -> bool {
    let p = normalize_rel(pattern);
    let s = normalize_rel(path);
    if glob_match(&p, &s) {
        return true;
    }
    if !p.contains(['*', '?', '[']) {
        let prefix = p.trim_end_matches('/');
        return s == prefix || s.starts_with(&format!("{prefix}/"));
    }
    // For glob patterns, also try matching with a `**/` prefix so that e.g.
    // `*.env` matches `config/.env` at any depth.
    if glob_match(&format!("**/{p}"), &s) || glob_match(&format!("**/{p}/**"), &s) {
        return true;
    }
    if let Some(base) = p.strip_suffix("/**") {
        return s.starts_with(&format!("{}/", base.trim_end_matches('/')));
    }
    false
}

/// Check whether a relative POSIX path falls inside an excluded directory.
pub(crate) fn is_excluded_rel(rel: &str, config: &Config) -> bool {
    let p = normalize_rel(rel);
    if p.split('/').any(|seg| seg == ".git") {
        return true;
    }
    for pattern in &config.paths.exclude {
        let pat = normalize_rel(pattern);
        if pat.is_empty() {
            continue;
        }
        if !pat.contains(['*', '?', '[']) {
            if p.split('/').any(|seg| seg == pat) || path_matches_glob(&pat, &p) {
                return true;
            }
        } else if glob_match(&pat, &p)
            || glob_match(&format!("{pat}/**"), &p)
            || glob_match(&format!("**/{pat}/**"), &p)
        {
            return true;
        }
    }
    false
}

/// Walk regular files under `root`, skipping symlinks and excluded directories.
pub(crate) fn walk_files(root: &Path, config: &Config) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            // Never follow symlinks outside the repository root.
            if file_type.is_symlink() {
                continue;
            }
            let abs = entry.path();
            let rel = crate::model::normalize_relative(root, &abs);
            if is_excluded_rel(&rel, config)
                || crate::project::scanner::is_gitignored_path(root, &rel, file_type.is_dir())
            {
                continue;
            }
            if file_type.is_dir() {
                dirs.push(abs);
            } else if file_type.is_file() {
                out.push((rel, abs));
                if out.len() >= 50_000 {
                    break;
                }
            }
        }
        if out.len() >= 50_000 {
            break;
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Read a UTF-8 text file, returning `None` for binary content.
pub(crate) fn read_text(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn in_changed_scope(path: &str, changed: Option<&[String]>) -> bool {
    match changed {
        None => true,
        Some(list) => {
            let p = normalize_rel(path);
            list.iter().any(|c| {
                let c = normalize_rel(c);
                p == c || p.starts_with(&format!("{c}/")) || c.starts_with(&format!("{p}/"))
            })
        }
    }
}

pub(crate) fn rule_finding(
    rule_id: &str,
    path: &str,
    message: impl Into<String>,
    line: Option<u32>,
) -> Finding {
    let mut finding = Finding::new(
        rule_id,
        RuleCategory::Structure,
        Severity::Medium,
        normalize_rel(path),
        message,
    );
    if let Some(line) = line {
        finding = finding.with_line(line);
    }
    if let Some(rule) = crate::kaizen::registry::rule(rule_id) {
        finding.category = rule.category;
        finding.severity = rule.severity;
        finding.rationale = rule.explanation.to_string();
        finding.remediation = rule.remediation.to_string();
        if !rule.baseline_eligible || rule.critical {
            finding = finding.ineligible_for_baseline();
        }
    }
    finding.language = Language::from_extension(extension_of(&finding.path));
    finding
}

pub(crate) fn dedup_findings(mut findings: Vec<Finding>) -> Vec<Finding> {
    findings.sort_by(|a, b| {
        (
            &a.rule_id,
            &a.path,
            a.line.unwrap_or(0),
            &a.message,
            &a.fingerprint,
        )
            .cmp(&(
                &b.rule_id,
                &b.path,
                b.line.unwrap_or(0),
                &b.message,
                &b.fingerprint,
            ))
    });
    let mut seen = HashSet::new();
    findings.retain(|f| seen.insert(f.fingerprint.clone()));
    findings
}

/// Return today's date in UTC as `YYYY-MM-DD`.
pub(crate) fn today_utc() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

/// An exception with an `expires` date before today is ignored.
pub fn is_expired(expires: Option<&str>) -> bool {
    let Some(date) = expires else {
        return false;
    };
    let Ok(parsed) = chrono::NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d") else {
        return false;
    };
    let Ok(today) = chrono::NaiveDate::parse_from_str(&today_utc(), "%Y-%m-%d") else {
        return false;
    };
    parsed < today
}

const BINARY_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "ico", "webp", "bmp", "pdf", "zip", "tar", "gz", "bz2", "xz",
    "7z", "rar", "exe", "dll", "so", "dylib", "wasm", "class", "pyc", "pyo", "woff", "woff2",
    "ttf", "eot", "otf", "mp3", "mp4", "mov", "avi", "bin", "dat", "db", "sqlite", "sqlite3",
];

pub(crate) fn is_binary_extension(path: &str) -> bool {
    BINARY_EXTENSIONS.contains(&extension_of(path).to_ascii_lowercase().as_str())
}

fn is_accidental_binary(path: &str) -> bool {
    let p = normalize_rel(path);
    let allowed_asset_dirs = [
        "assets/",
        "static/",
        "public/",
        "docs/",
        "images/",
        "fixtures/",
    ];
    !allowed_asset_dirs.iter().any(|dir| p.starts_with(dir))
}
