//! Git hygiene policies: commit messages, secret content, and prohibited paths.

use regex::Regex;

use crate::config::schema::{GitPolicy, Policies};
use crate::model::Finding;

use super::{basename, glob_match, is_binary_extension, normalize_rel, rule_finding};

const ALLOWED_COMMIT_TYPES: &[&str] = &[
    "feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore", "revert",
];

/// Validate a commit message (or PR title / merge message) using conventional
/// commit rules. Reads limits from `GitPolicy` (max subject length, max subject
/// words).
///
/// Returns human-readable error strings (empty when valid).
pub fn validate_commit_message(message: &str, policies: &GitPolicy) -> Vec<String> {
    let mut errors = Vec::new();
    let header = message
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    if header.is_empty() {
        return vec!["commit message must not be empty".to_string()];
    }

    if policies.conventional_commits {
        let re = Regex::new(
            r"^(feat|fix|docs|style|refactor|perf|test|build|ci|chore|revert)(?:\(([^()]+)\))?(!)?:\s+(.+)$",
        )
        .expect("static conventional commit regex is valid");
        match re.captures(header) {
            Some(caps) => {
                let subject = caps[4].trim().to_string();
                validate_subject(&subject, policies, &mut errors);
            }
            None => {
                errors.push(format!(
                    "commit message must use conventional format 'type(scope): subject' (allowed types: {})",
                    ALLOWED_COMMIT_TYPES.join(", ")
                ));
            }
        }
    } else {
        validate_subject(header, policies, &mut errors);
    }
    errors
}

/// Validate the subject line of a commit / PR title: non-empty, within length
/// and word limits, no trailing period.
fn validate_subject(subject: &str, policies: &GitPolicy, errors: &mut Vec<String>) {
    if subject.is_empty() {
        errors.push("commit subject must not be empty".to_string());
        return;
    }
    let len = subject.chars().count();
    if len > policies.max_subject_length {
        errors.push(format!(
            "commit subject exceeds maximum length of {} characters (got {len})",
            policies.max_subject_length
        ));
    }
    let words = subject.split_whitespace().count();
    if words > policies.max_subject_words {
        errors.push(format!(
            "commit subject exceeds maximum of {} words (got {words}): '{subject}'",
            policies.max_subject_words
        ));
    }
    if subject.ends_with('.') {
        errors.push("commit subject must not end with a period".to_string());
    }
}

/// Scan text content for high-confidence secrets, returning critical findings
/// that are never eligible for baseline grandfathering.
/// Scan a file's content, honoring explicit inline allow markers
/// (`gitleaks:allow` / `repoctl:allow`) used by auditable test fixtures.
pub fn scan_content_file(path: &str, content: &str, policies: &Policies) -> Vec<Finding> {
    let filtered = content
        .lines()
        .filter(|line| !line.contains("gitleaks:allow") && !line.contains("repoctl:allow"))
        .collect::<Vec<_>>()
        .join("\n");
    scan_content(path, &filtered, policies)
}

pub fn scan_content(path: &str, content: &str, policies: &Policies) -> Vec<Finding> {
    if !policies.git.reject_secrets && !policies.security.secret_scan {
        return Vec::new();
    }
    let aws_re = Regex::new(r"AKIA[0-9A-Z]{16}").expect("static AWS key regex is valid");
    let github_re = Regex::new(r"ghp_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{22,}")
        .expect("static GitHub token regex is valid");
    let private_key_re = Regex::new(r"-----BEGIN (?:[A-Z0-9 ]+ )?PRIVATE KEY-----")
        .expect("static private key regex is valid");
    let slack_re =
        Regex::new(r"xox[baprs]-[A-Za-z0-9-]{10,}").expect("static Slack token regex is valid");
    let assignment_re = Regex::new(
        r#"(?i)\b(?:api[_-]?key|secret(?:[_-]?key)?|password|passwd|access[_-]?token|auth[_-]?token|client[_-]?secret|token)\b\s*[:=]\s*["']?([A-Za-z0-9_\-/+.=]{20,})["']?"#,
    )
    .expect("static secret assignment regex is valid");

    let p = normalize_rel(path);
    let mut findings = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        let line_no = (idx + 1) as u32;
        let mut kinds: Vec<&'static str> = Vec::new();

        for m in aws_re.find_iter(line) {
            if is_alnum_boundary(line, m.start(), m.end()) {
                kinds.push("AWS access key");
                break;
            }
        }
        if github_re.is_match(line) {
            kinds.push("GitHub token");
        }
        if private_key_re.is_match(line) {
            kinds.push("private key header");
        }
        if slack_re.is_match(line) {
            kinds.push("Slack token");
        }
        for caps in assignment_re.captures_iter(line) {
            if looks_like_secret_value(&caps[1]) {
                kinds.push("high-entropy secret assignment");
                break;
            }
        }

        for kind in kinds {
            let mut finding = rule_finding(
                "KZN-SEC-001",
                &p,
                format!("Potential {kind} detected in tracked content"),
                Some(line_no),
            );
            finding = finding.ineligible_for_baseline();
            findings.push(finding);
        }
    }
    super::dedup_findings(findings)
}

fn is_alnum_boundary(line: &str, start: usize, end: usize) -> bool {
    let before = line[..start].chars().next_back();
    let after = line[end..].chars().next();
    !before.is_some_and(|c| c.is_ascii_alphanumeric())
        && !after.is_some_and(|c| c.is_ascii_alphanumeric())
}

fn looks_like_secret_value(value: &str) -> bool {
    if value.len() < 20 || value.starts_with('$') || value.starts_with('<') {
        return false;
    }
    let lower = value.to_ascii_lowercase();
    const PLACEHOLDERS: &[&str] = &[
        "example",
        "placeholder",
        "changeme",
        "your_",
        "dummy",
        "fake",
        "sample",
        "test_",
        "mock",
        "process.env",
        "os.environ",
        "env.",
        "${",
        "0000000000",
    ];
    if PLACEHOLDERS.iter().any(|p| lower.contains(p)) {
        return false;
    }
    let mut classes = 0u8;
    if value.chars().any(|c| c.is_ascii_lowercase()) {
        classes += 1;
    }
    if value.chars().any(|c| c.is_ascii_uppercase()) {
        classes += 1;
    }
    if value.chars().any(|c| c.is_ascii_digit()) {
        classes += 1;
    }
    if value.chars().any(|c| !c.is_ascii_alphanumeric()) {
        classes += 1;
    }
    if classes < 2 {
        return false;
    }
    let unique = value
        .chars()
        .collect::<std::collections::HashSet<_>>()
        .len();
    (unique as f64 / value.chars().count() as f64) >= 0.45
}

/// Whether a path matches prohibited-file globs or carries a binary extension.
pub fn is_prohibited_path(path: &str, policies: &GitPolicy) -> bool {
    let p = normalize_rel(path);
    let name = basename(&p);
    for pattern in &policies.prohibited_files {
        let pat = normalize_rel(pattern);
        if pat.contains('/') {
            if glob_match(&pat, &p) || glob_match(&format!("**/{pat}"), &p) {
                return true;
            }
        } else if glob_match(&pat, name) || glob_match(&pat, &p) {
            return true;
        }
    }
    is_binary_extension(&p)
}
