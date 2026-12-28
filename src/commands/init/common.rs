//! Shared metadata helpers for `repoctl init`.

use std::path::Path;

use crate::config::schema::Config;
use crate::model::{Language, Project};

/// Resolve the GitHub owner handle used in `CODEOWNERS` and `docs/ownership.yaml`.
///
/// Precedence: explicit `--owner`, `git config user.github`, `git config user.name`,
/// then a clearly-marked placeholder that a human should replace.
pub(crate) fn resolve_owner(root: &Path, explicit: Option<&str>) -> String {
    explicit
        .map(str::to_string)
        .filter(|s| valid_owner(s))
        .or_else(|| git_config(root, "user.github").filter(|s| valid_owner(s)))
        .or_else(|| git_config(root, "user.name").filter(|s| valid_owner(s)))
        .unwrap_or_else(|| "userNameofGithubAccount".to_string())
}

/// GitHub handles/teams contain no whitespace or punctuation beyond `-`, `_`, `/`.
pub(crate) fn valid_owner(value: &str) -> bool {
    let handle = value.trim().trim_start_matches('@');
    !handle.is_empty()
        && !handle.contains(char::is_whitespace)
        && handle
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'))
}

fn git_config(root: &Path, key: &str) -> Option<String> {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .args(["config", key])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Human-readable project name for generated docs and templates.
pub(crate) fn project_name(root: &Path, project: &Project, config: &Config) -> String {
    if let Some(name) = config
        .project
        .name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        return name.to_string();
    }
    if !project.name.trim().is_empty() && project.name != "unknown" {
        return project.name.clone();
    }
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".to_string())
}

/// Top-level source/test roots worth declaring in generated ownership and invariants.
pub(crate) fn source_roots(root: &Path) -> Vec<String> {
    const CANDIDATES: &[&str] = &[
        "src", "lib", "app", "python", "crates", "packages", "tests", "test",
    ];
    CANDIDATES
        .iter()
        .filter(|dir| root.join(dir).is_dir())
        .map(|dir| format!("{dir}/**"))
        .collect()
}

/// Extension globs for detected languages so root-level source files are covered.
pub(crate) fn language_globs(detected: &[Language]) -> Vec<String> {
    let langs: Vec<Language> = if detected.is_empty() {
        Language::ALL.to_vec()
    } else {
        detected.to_vec()
    };
    let mut globs = Vec::new();
    for lang in langs {
        for ext in match lang {
            Language::Python => &["*.py"][..],
            Language::Rust => &["*.rs"],
            Language::JavaScript => &["*.js", "*.jsx", "*.mjs", "*.cjs"],
            Language::TypeScript => &["*.ts", "*.tsx"],
        } {
            if !globs.iter().any(|g| g == ext) {
                globs.push((*ext).to_string());
            }
        }
    }
    globs
}

/// Merge source-root and language globs for ownership/invariant generation.
pub(crate) fn coverage_globs(root: &Path, detected: &[Language]) -> Vec<String> {
    let mut globs = source_roots(root);
    globs.extend(language_globs(detected));
    globs.dedup();
    globs
}
