//! Compact agent context packet construction and Markdown rendering.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_yaml::Value;

use crate::config::schema::{Config, Policies};
use crate::model::{normalize_path, AgentContext, GitDiffReport, Language, Project, ToolStatus};

const MAX_INVARIANTS: usize = 12;
const MAX_RECOMMENDED_CHECKS: usize = 12;

/// Build a concise, deterministic context packet for coding agents.
pub fn build(
    root: &Path,
    project: &Project,
    config: &Config,
    policies: &Policies,
    tool_statuses: &[ToolStatus],
    git: &GitDiffReport,
) -> AgentContext {
    let root_display = normalize_path(root).to_string_lossy().replace('\\', "/");
    let project_name = config
        .project
        .name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if project.name.trim().is_empty() {
                root.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "repository".to_string())
            } else {
                project.name.clone()
            }
        });

    let mut languages = BTreeSet::new();
    for detection in &project.languages {
        languages.insert(detection.language.as_str().to_string());
    }
    if let crate::config::schema::LanguagesSetting::Explicit(explicit) = &config.project.languages {
        for language in explicit {
            languages.insert(language.as_str().to_string());
        }
    }
    let languages: Vec<String> = languages.into_iter().collect();

    let mut packages: Vec<String> = project
        .packages
        .iter()
        .map(|pkg| {
            let mut text = format!("{} ({}, {})", pkg.name, pkg.language, pkg.root);
            if let Some(pm) = &pkg.package_manager {
                if !pm.is_empty() && pm != "auto" {
                    text.push_str(&format!(" [{pm}]"));
                }
            }
            text
        })
        .collect();
    packages.sort();
    packages.dedup();

    let mut config_paths = crate::config::load::config_paths(root);
    config_paths.sort();
    config_paths.dedup();

    let ownership_summary = load_ownership(root, &policies.architecture.ownership_file);
    let invariants = load_invariants(root, &policies.invariants.file);

    let commands = vec![
        "repoctl agent".to_string(),
        "repoctl check".to_string(),
        "repoctl test".to_string(),
        "repoctl verify".to_string(),
        "repoctl commit-gate".to_string(),
        "repoctl kaizen".to_string(),
        "repoctl release".to_string(),
    ];

    let mut missing_tools: Vec<String> = tool_statuses
        .iter()
        .filter(|t| t.required && !t.available)
        .map(|t| t.name.clone())
        .collect();
    missing_tools.sort();
    missing_tools.dedup();

    let branch = git.branch.as_deref().unwrap_or("detached");
    let mut git_status = format!(
        "branch: {branch}; staged: {}, unstaged: {}, untracked: {}",
        git.staged.len(),
        git.unstaged.len(),
        git.untracked.len()
    );
    if git.clean_tree {
        git_status.push_str("; clean");
    }

    let changed_paths = git.all_changed_paths();
    let recommended_checks = recommended_checks(config, &languages, &changed_paths);

    let instruction_file = if config.agents.instruction_file.trim().is_empty() {
        "AGENTS.md".to_string()
    } else {
        config.agents.instruction_file.clone()
    };
    let agent_rules = vec![
        format!("Read {instruction_file} and relevant docs/ policies before changing code."),
        "Do not modify docs/policies.yaml, docs/config.yaml, or .repoctl/baseline.json without human review."
            .to_string(),
        "Never weaken policies or edit the baseline to bypass failing checks.".to_string(),
        "Report skipped checks as skipped with reasons; never claim they passed.".to_string(),
        "No shortcut bypasses: run focused tests, repoctl check, and repoctl commit-gate."
            .to_string(),
        "Inspect the complete Git diff and report remaining risks.".to_string(),
    ];

    AgentContext {
        project_name,
        root: root_display,
        languages,
        packages,
        config_paths,
        ownership_summary,
        invariants,
        commands,
        missing_tools,
        git_status,
        changed_paths,
        recommended_checks,
        agent_rules,
    }
}

/// Render the context packet as concise, provider-neutral Markdown.
pub fn render_markdown(ctx: &AgentContext) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Agent Context: {}\n\n", ctx.project_name));

    out.push_str("## Languages & Packages\n");
    push_list(&mut out, "Languages", &ctx.languages);
    push_list(&mut out, "Packages", &ctx.packages);

    out.push_str("\n## Configuration & Ownership\n");
    push_list(&mut out, "Config", &ctx.config_paths);
    if ctx.ownership_summary.is_empty() {
        out.push_str("Ownership: none declared\n");
    } else {
        out.push_str("Ownership:\n");
        for (path, owner) in &ctx.ownership_summary {
            out.push_str(&format!("- `{path}` -> {owner}\n"));
        }
    }
    push_list(&mut out, "Invariants", &ctx.invariants);

    out.push_str("\n## Commands\n");
    push_list(&mut out, "", &ctx.commands);

    out.push_str("\n## Missing Required Tools\n");
    push_list_empty_default(&mut out, "", &ctx.missing_tools, "none");

    out.push_str("\n## Git Status\n");
    out.push_str(&format!("{}\n", ctx.git_status));
    push_list_empty_default(&mut out, "Changed paths", &ctx.changed_paths, "none");

    out.push_str("\n## Recommended Checks\n");
    push_list(&mut out, "", &ctx.recommended_checks);

    out.push_str("\n## Agent Rules\n");
    push_list(&mut out, "", &ctx.agent_rules);

    out
}

fn push_list(out: &mut String, label: &str, items: &[String]) {
    push_list_empty_default(out, label, items, "none");
}

fn push_list_empty_default(out: &mut String, label: &str, items: &[String], empty: &str) {
    let prefix = if label.is_empty() {
        String::new()
    } else {
        format!("{label}: ")
    };
    if items.is_empty() {
        out.push_str(&format!("{prefix}{empty}\n"));
    } else if label.is_empty() {
        for item in items {
            out.push_str(&format!("- {item}\n"));
        }
    } else {
        out.push_str(&format!("{label}:\n"));
        for item in items {
            out.push_str(&format!("- {item}\n"));
        }
    }
}

fn load_ownership(root: &Path, configured_file: &str) -> BTreeMap<String, String> {
    let rel = if configured_file.trim().is_empty() {
        "docs/ownership.yaml"
    } else {
        configured_file
    };
    let Ok(content) = fs::read_to_string(root.join(rel)) else {
        return BTreeMap::new();
    };
    let Ok(value) = serde_yaml::from_str::<Value>(&content) else {
        return BTreeMap::new();
    };
    let mut owners = BTreeMap::new();
    collect_ownership(&value, &mut owners);
    owners
}

fn collect_ownership(value: &Value, out: &mut BTreeMap<String, String>) {
    match value {
        Value::Mapping(map) => {
            if let Some(section) = map.get("ownership").or_else(|| map.get("owners")) {
                collect_ownership(section, out);
            }
            for (key, val) in map {
                let Some(path) = scalar_string(key) else {
                    continue;
                };
                if path == "ownership" || path == "owners" || path == "version" {
                    continue;
                }
                match val {
                    Value::Mapping(entry) => {
                        if let Some(owner) = find_owner_field(entry) {
                            out.insert(path, owner);
                        } else {
                            collect_ownership(val, out);
                        }
                    }
                    Value::Sequence(_) => collect_ownership(val, out),
                    _ => {
                        if let Some(owner) = scalar_string(val) {
                            out.insert(path, owner);
                        }
                    }
                }
            }
        }
        Value::Sequence(seq) => {
            for item in seq {
                if let Value::Mapping(entry) = item {
                    if let (Some(path), Some(owner)) = (
                        entry.get("path").and_then(scalar_string),
                        find_owner_field(entry),
                    ) {
                        out.insert(path, owner);
                    } else {
                        collect_ownership(item, out);
                    }
                } else {
                    collect_ownership(item, out);
                }
            }
        }
        _ => {}
    }
}

fn find_owner_field(map: &serde_yaml::Mapping) -> Option<String> {
    for key in ["owner", "team", "maintainers", "contact"] {
        if let Some(value) = map.get(key) {
            if let Some(text) = scalar_string(value) {
                return Some(text);
            }
        }
    }
    None
}

fn scalar_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn load_invariants(root: &Path, configured_file: &str) -> Vec<String> {
    let rel = if configured_file.trim().is_empty() {
        "docs/invariants.md"
    } else {
        configured_file
    };
    let Ok(content) = fs::read_to_string(root.join(rel)) else {
        return Vec::new();
    };
    let mut invariants = Vec::new();
    let mut current: Option<String> = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(body) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            if let Some(prev) = current.take() {
                invariants.push(prev);
            }
            // Skip opaque rule-id tags like `[INV-001]`; only the description is useful.
            let body = body.trim();
            let body = if let Some(rest) = body.strip_prefix('`') {
                rest.split_once('`')
                    .map(|(inner, tail)| format!("{inner}{tail}"))
                    .unwrap_or_else(|| body.to_string())
            } else {
                body.to_string()
            };
            let body = body
                .strip_prefix('[')
                .and_then(|rest| rest.split_once("] "))
                .map(|(_, rest)| rest.trim())
                .unwrap_or(body.as_str());
            if !body.is_empty() {
                current = Some(body.to_string());
            }
        } else if let Some(ref mut prev) = current {
            if !trimmed.is_empty() && (line.starts_with(' ') || line.starts_with('\t')) {
                prev.push(' ');
                prev.push_str(trimmed);
            } else {
                invariants.push(current.take().unwrap());
            }
        }
    }
    if let Some(prev) = current {
        invariants.push(prev);
    }
    invariants.truncate(MAX_INVARIANTS);
    invariants
}

fn recommended_checks(config: &Config, languages: &[String], changed: &[String]) -> Vec<String> {
    let mut checks: Vec<String> = Vec::new();
    let mut push = |item: String| {
        if !checks.contains(&item) {
            checks.push(item);
        }
    };

    push("repoctl check".to_string());
    if changed.is_empty() {
        push("repoctl test".to_string());
    } else {
        push("repoctl test --changed".to_string());
    }

    for name in languages {
        let Ok(language) = name.parse::<Language>() else {
            continue;
        };
        let tools = config.tools.for_language(language);
        match language {
            Language::Python => {
                let formatter = tools.get("formatter").unwrap_or("ruff");
                push(if formatter == "ruff" {
                    "ruff format --check".to_string()
                } else {
                    format!("{formatter} --check")
                });
                let linter = tools.get("linter").unwrap_or("ruff");
                push(if linter == "ruff" {
                    "ruff check".to_string()
                } else {
                    linter.to_string()
                });
                if let Some(typechecker) = tools.get("typechecker") {
                    push(typechecker.to_string());
                }
                if let Some(tester) = tools.get("tester") {
                    if tester != "auto" {
                        push(tester.to_string());
                    }
                }
            }
            Language::JavaScript | Language::TypeScript => {
                if let Some(formatter) = tools.get("formatter") {
                    push(format!("{formatter} --check"));
                }
                if let Some(linter) = tools.get("linter") {
                    push(linter.to_string());
                }
                if language == Language::TypeScript {
                    if let Some(typechecker) = tools.get("typechecker") {
                        push(typechecker.to_string());
                    }
                }
            }
            Language::Rust => {
                push("cargo fmt --check".to_string());
                push("cargo clippy --all-targets -- -D warnings".to_string());
                push("cargo test".to_string());
            }
        }
    }

    if changed.iter().any(|path| is_high_impact_path(path)) {
        push("repoctl verify".to_string());
    }
    checks.truncate(MAX_RECOMMENDED_CHECKS);
    checks
}

fn is_high_impact_path(path: &str) -> bool {
    let p = path.trim_start_matches("./").replace('\\', "/");
    p.starts_with(".repoctl/")
        || matches!(p.as_str(), "docs/config.yaml" | "docs/policies.yaml")
        || matches!(
            p.as_str(),
            "Cargo.toml"
                | "Cargo.lock"
                | "pyproject.toml"
                | "requirements.txt"
                | "package.json"
                | "package-lock.json"
                | "pnpm-lock.yaml"
                | "yarn.lock"
                | "docs/ownership.yaml"
                | "docs/invariants.md"
                | "AGENTS.md"
        )
}
