//! Executable repository invariants declared in `docs/invariants.md`.

use std::path::Path;

use regex::Regex;

use crate::config::schema::{Config, Policies};
use crate::model::{Finding, Project};

use super::{
    dedup_findings, in_changed_scope, is_excluded_rel, is_vendor_or_build_path, normalize_rel,
    path_matches_glob, read_text, rule_finding, walk_files,
};

const TOKEN: &str = r#"(?:`[^`]+`|"[^"]*"|'[^']*'|\S+)"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Forbid,
    Require,
}

#[derive(Debug, Clone)]
enum Matcher {
    Literal(String),
    Regex(Regex),
}

impl Matcher {
    fn from_pattern(raw: &str) -> Option<Self> {
        let unquoted = unquote(raw);
        if let Some(rest) = unquoted.strip_prefix("regex:") {
            return Regex::new(rest.trim()).ok().map(Self::Regex);
        }
        if unquoted.len() > 2 && unquoted.starts_with('/') && unquoted.ends_with('/') {
            return Regex::new(&unquoted[1..unquoted.len() - 1])
                .ok()
                .map(Self::Regex);
        }
        if unquoted.is_empty() {
            return None;
        }
        Some(Self::Literal(unquoted))
    }

    fn find_in(&self, line: &str) -> Option<String> {
        match self {
            Self::Literal(text) => line.contains(text).then(|| text.clone()),
            Self::Regex(re) => re.find(line).map(|m| m.as_str().to_string()),
        }
    }
}

#[derive(Debug, Clone)]
struct Invariant {
    rule_id: String,
    kind: Kind,
    glob: Option<String>,
    target: String,
    matcher: Option<Matcher>,
}

pub fn check(
    root: &Path,
    _project: &Project,
    config: &Config,
    policies: &Policies,
    changed: Option<&[String]>,
) -> Vec<Finding> {
    if !policies.invariants.enforce {
        return Vec::new();
    }
    let invariants_path = root.join(normalize_rel(&policies.invariants.file));
    let Some(content) = read_text(&invariants_path) else {
        return Vec::new();
    };
    let invariants = parse_invariants(&content);
    if invariants.is_empty() {
        return Vec::new();
    }

    let files = walk_files(root, config);
    let mut findings = Vec::new();

    for inv in &invariants {
        match inv.kind {
            Kind::Require => {
                if !required_path_exists(root, &inv.target, &files) {
                    findings.push(rule_finding(
                        &inv.rule_id,
                        &inv.target,
                        format!(
                            "Invariant {} violated: required path '{}' is missing",
                            inv.rule_id, inv.target
                        ),
                        None,
                    ));
                }
            }
            Kind::Forbid => {
                let Some(matcher) = &inv.matcher else {
                    continue;
                };
                for (rel, abs) in &files {
                    if !in_changed_scope(rel, changed) {
                        continue;
                    }
                    if !is_candidate_file(rel, &policies.invariants.file) {
                        continue;
                    }
                    if let Some(glob) = &inv.glob {
                        if !path_matches_glob(glob, rel) {
                            continue;
                        }
                    }
                    let Some(text) = read_text(abs) else {
                        continue;
                    };
                    for (idx, line) in text.lines().enumerate() {
                        if let Some(matched) = matcher.find_in(line) {
                            findings.push(rule_finding(
                                &inv.rule_id,
                                rel,
                                format!(
                                    "Invariant {} violated: '{}' must not appear (matched '{}')",
                                    inv.rule_id, inv.target, matched
                                ),
                                Some((idx + 1) as u32),
                            ));
                            break;
                        }
                    }
                }
            }
        }
    }

    dedup_findings(findings)
}

fn is_candidate_file(rel: &str, invariants_file: &str) -> bool {
    let p = normalize_rel(rel);
    if p == normalize_rel(invariants_file) || p == ".repoctl/baseline.json" {
        return false;
    }
    if is_excluded_rel(&p, &Config::default()) || is_vendor_or_build_path(&p) {
        return false;
    }
    let lower = p.to_ascii_lowercase();
    !lower.ends_with(".md") && !lower.ends_with(".lock")
}

fn required_path_exists(root: &Path, target: &str, files: &[(String, std::path::PathBuf)]) -> bool {
    let p = normalize_rel(target);
    if root.join(&p).exists() {
        return true;
    }
    if p.contains(['*', '?', '[']) {
        return files.iter().any(|(rel, _)| path_matches_glob(&p, rel))
            || files
                .iter()
                .any(|(rel, _)| rel.split('/').any(|seg| super::glob_match(&p, seg)));
    }
    false
}

fn parse_invariants(content: &str) -> Vec<Invariant> {
    let bullet_re = Regex::new(r"^\s*[-*+]\s+(?:\[(INV-[A-Za-z0-9_-]+)\]\s*)?(.*?)\s*$")
        .expect("static invariant bullet regex is valid");
    let forbid_re = Regex::new(&format!(r"^forbid\s+({TOKEN})\s+in\s+({TOKEN})(?:\s.*)?$"))
        .expect("static forbid regex is valid");
    let require_re = Regex::new(&format!(r"^require\s+({TOKEN})(?:\s.*)?$"))
        .expect("static require regex is valid");
    let must_not_match_re = Regex::new(&format!(
        r"^({TOKEN})\s+must\s+not\s+match\s+({TOKEN})(?:\s.*)?$"
    ))
    .expect("static must-not-match regex is valid");
    let must_not_contain_re = Regex::new(&format!(
        r"^(?:({TOKEN})\s+)?must\s+not\s+contain\s+({TOKEN})(?:\s.*)?$"
    ))
    .expect("static must-not-contain regex is valid");
    let quoted_re = Regex::new(r#"`[^`]+`|"[^"]*"|'[^']*'"#).expect("static quoted regex is valid");

    let mut out = Vec::new();
    for line in content.lines() {
        let Some(caps) = bullet_re.captures(line) else {
            continue;
        };
        let rule_id = caps
            .get(1)
            .map(|m| format!("KZN-{}", m.as_str().to_ascii_uppercase()))
            .unwrap_or_else(|| "KZN-INV-000".to_string());
        let body = caps[2].trim();
        let lower = body.to_ascii_lowercase();

        if let Some(c) = forbid_re.captures(body) {
            if let Some(matcher) = Matcher::from_pattern(&c[1]) {
                out.push(Invariant {
                    rule_id,
                    kind: Kind::Forbid,
                    glob: Some(unquote(&c[2])),
                    target: matcher_label(&matcher),
                    matcher: Some(matcher),
                });
            }
            continue;
        }
        if let Some(c) = require_re.captures(body) {
            let target = unquote(&c[1]);
            if !target.is_empty() {
                out.push(Invariant {
                    rule_id,
                    kind: Kind::Require,
                    glob: None,
                    target,
                    matcher: None,
                });
            }
            continue;
        }
        if let Some(c) = must_not_match_re.captures(body) {
            if let Some(matcher) = Matcher::from_pattern(&c[2]) {
                out.push(Invariant {
                    rule_id,
                    kind: Kind::Forbid,
                    glob: Some(unquote(&c[1])),
                    target: matcher_label(&matcher),
                    matcher: Some(matcher),
                });
            }
            continue;
        }
        if let Some(c) = must_not_contain_re.captures(body) {
            let glob = c.get(1).map(|m| unquote(m.as_str()));
            if let Some(matcher) = Matcher::from_pattern(&c[2]) {
                out.push(Invariant {
                    rule_id,
                    kind: Kind::Forbid,
                    glob,
                    target: matcher_label(&matcher),
                    matcher: Some(matcher),
                });
            }
            continue;
        }
        // Plain markdown bullet statements are interpreted only when the forbidden
        // literal is quoted; unparseable prose is ignored safely.
        if lower.starts_with("must not") {
            if let Some(quoted) = quoted_re.find(body) {
                let matcher = Matcher::from_pattern(quoted.as_str());
                let glob = body
                    .rsplit_once(" in ")
                    .map(|(_, g)| unquote(g.trim()))
                    .filter(|g| !g.is_empty());
                if let Some(matcher) = matcher {
                    out.push(Invariant {
                        rule_id,
                        kind: Kind::Forbid,
                        glob,
                        target: matcher_label(&matcher),
                        matcher: Some(matcher),
                    });
                }
            }
        }
    }
    out
}

fn matcher_label(matcher: &Matcher) -> String {
    match matcher {
        Matcher::Literal(s) => s.clone(),
        Matcher::Regex(re) => format!("regex:{}", re.as_str()),
    }
}

fn unquote(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('`') && s.ends_with('`'))
            || (s.starts_with('"') && s.ends_with('"'))
            || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}
