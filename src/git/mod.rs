//! Read-only Git integration.
//!
//! Every Git invocation uses an argument array (`git -C <root> ...`) and never
//! stages, commits, pushes, or otherwise mutates repository state. Paths are
//! parsed from NUL-delimited porcelain output so spaces, tabs, Unicode, and
//! renames are handled safely.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::schema::Policies;
use crate::error::{RepoctlError, Result};
use crate::model::{normalize_path, GitChange, GitDiffReport};

/// Run a read-only Git command rooted at `root` and return its stdout.
pub fn run_git(root: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| RepoctlError::ToolFailure(format!("failed to invoke git: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let detail = if stderr.is_empty() {
            format!("git {} failed: {}", args.join(" "), output.status)
        } else {
            stderr
        };
        return Err(RepoctlError::ToolFailure(detail));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Return true when `root` is inside a Git working tree.
pub fn is_git_repo(root: &Path) -> bool {
    run_git(root, &["rev-parse", "--is-inside-work-tree"])
        .map(|out| out.trim() == "true")
        .unwrap_or(false)
}

/// Walk up from the current directory looking for `.git` (directory or
/// worktree file) or `.repoctl`, returning the normalized root.
pub fn find_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir().map_err(|e| {
        RepoctlError::Configuration(format!("cannot determine current directory: {e}"))
    })?;
    let start = normalize_path(&cwd);
    for dir in start.ancestors() {
        if dir.join(".git").exists() || dir.join(".repoctl").exists() {
            return Ok(normalize_path(dir));
        }
    }
    Err(RepoctlError::Configuration(
        "no repository root found (looked for .git or .repoctl in current directory and ancestors)"
            .to_string(),
    ))
}

/// Inspect staged, unstaged, and untracked changes without modifying Git state.
///
/// Non-Git repositories are treated as clean rather than failing: the returned
/// report has no changes and `clean_tree = true`, so passive callers can still
/// produce a valid packet or report.
pub fn diff_report(
    root: &Path,
    commit_message: Option<&str>,
    policies: &Policies,
) -> Result<GitDiffReport> {
    let mut report = GitDiffReport::default();

    if let Some(message) = commit_message {
        let errors = crate::policy::git::validate_commit_message(message, &policies.git);
        report.commit_message = Some(message.to_string());
        report.message_valid = Some(errors.is_empty());
        report.message_errors = errors;
    }

    if !is_git_repo(root) {
        // Documented graceful fallback: no Git metadata means no pending changes.
        report.clean_tree = true;
        return Ok(report);
    }

    report.branch = run_git(root, &["branch", "--show-current"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    report.head = run_git(root, &["rev-parse", "--short", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let status_out = run_git(root, &["status", "--porcelain=v1", "-z"])?;
    let entries = parse_porcelain_v1_z(&status_out);
    for (status, path) in entries {
        let bytes = status.as_bytes();
        let x = bytes.first().copied().unwrap_or(b' ');
        let y = bytes.get(1).copied().unwrap_or(b' ');
        if x == b'?' && y == b'?' {
            report.untracked.push(path);
            continue;
        }
        let change = GitChange {
            path: path.clone(),
            status: status.clone(),
            staged: x != b' ' && x != b'?' && x != b'!',
            added: 0,
            deleted: 0,
        };
        if change.staged {
            report.staged.push(change.clone());
        }
        if y != b' ' && y != b'?' && y != b'!' {
            report.unstaged.push(change);
        }
    }

    let cached_stats = parse_numstat(&run_git(root, &["diff", "--numstat", "--cached", "-z"])?);
    let worktree_stats = parse_numstat(&run_git(root, &["diff", "--numstat", "-z"])?);
    apply_numstat(&mut report.staged, &cached_stats);
    apply_numstat(&mut report.unstaged, &worktree_stats);

    report.staged.sort_by(|a, b| a.path.cmp(&b.path));
    report.unstaged.sort_by(|a, b| a.path.cmp(&b.path));
    report.untracked.sort();
    report.untracked.dedup();
    report.clean_tree =
        report.staged.is_empty() && report.unstaged.is_empty() && report.untracked.is_empty();
    Ok(report)
}

/// Parse `git status --porcelain=v1 -z` into `(XY status, path)` pairs.
///
/// With `-z` paths are unquoted and NUL-terminated. For renames and copies
/// (`R`/`C`), git emits an extra NUL-terminated original path immediately
/// after the new path; that extra token is consumed here.
fn parse_porcelain_v1_z(output: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    let mut tokens = output.split('\0');
    while let Some(token) = tokens.next() {
        if token.len() < 4 || !token.is_char_boundary(3) {
            continue;
        }
        let status = &token[..2];
        let path = &token[3..];
        if path.is_empty() {
            continue;
        }
        if status.contains('R') || status.contains('C') {
            let _orig = tokens.next();
        }
        entries.push((status.to_string(), path.to_string()));
    }
    entries
}

/// Parse `git diff --numstat -z` into `path -> (added, deleted)`.
///
/// Binary files report `-` for both counts (treated as 0). Rename/copy records
/// have an empty path field followed by the old and new NUL-terminated paths;
/// the new path is used so it matches `git status` output.
fn parse_numstat(output: &str) -> BTreeMap<String, (usize, usize)> {
    let mut stats = BTreeMap::new();
    let tokens: Vec<&str> = output.split('\0').collect();
    let mut i = 0;
    while i < tokens.len() {
        let token = tokens[i];
        i += 1;
        if token.is_empty() {
            continue;
        }
        let Some(first_tab) = token.find('\t') else {
            continue;
        };
        let Some(second_tab) = token[first_tab + 1..].find('\t').map(|p| first_tab + 1 + p) else {
            continue;
        };
        let added = parse_count(&token[..first_tab]);
        let deleted = parse_count(&token[first_tab + 1..second_tab]);
        let path = &token[second_tab + 1..];
        if path.is_empty() {
            // Rename/copy: old path, then new path.
            let _old = tokens.get(i);
            i += 1;
            if let Some(&new_path) = tokens.get(i) {
                i += 1;
                if !new_path.is_empty() {
                    stats.insert(new_path.to_string(), (added, deleted));
                }
            }
        } else {
            stats.insert(path.to_string(), (added, deleted));
        }
    }
    stats
}

fn parse_count(field: &str) -> usize {
    if field == "-" {
        0
    } else {
        field.trim().parse::<usize>().unwrap_or(0)
    }
}

fn apply_numstat(changes: &mut [GitChange], stats: &BTreeMap<String, (usize, usize)>) {
    for change in changes {
        let (added, deleted) = stats.get(&change.path).copied().unwrap_or((0, 0));
        change.added = added;
        change.deleted = deleted;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_status_and_numstat_with_unicode_and_binary() {
        let status =
            "M  src/a file.rs\0A  é file.txt\0R  new name.rs\0old name.rs\0?? untracked dir/\0";
        let entries = parse_porcelain_v1_z(status);
        assert_eq!(
            entries,
            vec![
                ("M ".to_string(), "src/a file.rs".to_string()),
                ("A ".to_string(), "é file.txt".to_string()),
                ("R ".to_string(), "new name.rs".to_string()),
                ("??".to_string(), "untracked dir/".to_string()),
            ]
        );
        let stats = parse_numstat("2\t1\tsrc/a file.rs\0-\t-\té file.txt\0");
        assert_eq!(stats.get("src/a file.rs"), Some(&(2, 1)));
        assert_eq!(stats.get("é file.txt"), Some(&(0, 0)));
    }

    #[test]
    fn parses_rename_numstat_record() {
        let stats = parse_numstat("1\t0\t\0old name.rs\0new name.rs\0");
        assert_eq!(stats.get("new name.rs"), Some(&(1, 0)));
    }
}
