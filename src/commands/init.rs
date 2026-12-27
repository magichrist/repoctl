//! `repoctl init` — initialize a repository for repoctl management.
//!
//! Detects languages and tooling from the current directory tree, then writes
//! `.repoctl/`, `docs/invariants.md`, `AGENTS.md`, `.agents/Skill.md`, and
//! `.github/` CI/issue/PR/security templates. Existing files are preserved
//! unless `--force` is given. Requires a Git repository.

use std::collections::BTreeMap;
use std::path::Path;

use crate::commands::emit;
use crate::config::schema::{
    default_excludes, AutoOrPaths, Config, DetectionConfig, LanguagesSetting, PathsConfig,
    Policies, ToolSelection,
};
use crate::error::{EXIT_OK, Result};
use crate::model::{Language, OutputFormat};
use crate::project;

/// Language detection hint used to pick default tools for `config.yaml`.
fn language_tools(language: Language) -> BTreeMap<String, String> {
    match language {
        Language::Python => BTreeMap::from([
            ("formatter".to_string(), "ruff".to_string()),
            ("linter".to_string(), "ruff".to_string()),
            ("typechecker".to_string(), "pyright".to_string()),
            ("tester".to_string(), "pytest".to_string()),
        ]),
        Language::JavaScript => BTreeMap::from([
            ("formatter".to_string(), "prettier".to_string()),
            ("linter".to_string(), "eslint".to_string()),
            ("tester".to_string(), "auto".to_string()),
        ]),
        Language::TypeScript => BTreeMap::from([
            ("formatter".to_string(), "prettier".to_string()),
            ("linter".to_string(), "eslint".to_string()),
            ("typechecker".to_string(), "tsc".to_string()),
            ("tester".to_string(), "auto".to_string()),
        ]),
        Language::Rust => BTreeMap::from([
            ("formatter".to_string(), "rustfmt".to_string()),
            ("linter".to_string(), "clippy".to_string()),
            ("typechecker".to_string(), "cargo-check".to_string()),
            ("tester".to_string(), "cargo".to_string()),
        ]),
    }
}

/// Build a `Config` with only the detected languages enabled.
fn build_config(detected: &[Language]) -> Config {
    let mut supported: Vec<Language> = Vec::new();
    let mut explicit: Vec<Language> = Vec::new();
    for lang in Language::ALL {
        if detected.contains(&lang) {
            supported.push(lang);
            explicit.push(lang);
        }
    }
    Config {
        version: 1,
        project: crate::config::schema::ProjectConfig {
            name: None,
            languages: LanguagesSetting::Explicit(explicit),
        },
        detection: DetectionConfig {
            enabled: true,
            supported,
            monorepo: true,
            classify_generated: true,
        },
        paths: PathsConfig {
            source: AutoOrPaths::default(),
            tests: AutoOrPaths::default(),
            exclude: default_excludes(),
        },
        tools: Default::default(),
        agents: Default::default(),
        workflow: Default::default(),
        exceptions: Vec::new(),
    }
}

/// Write `config.yaml` with detected languages and their default tools.
fn write_config_yaml(root: &Path, detected: &[Language]) -> Result<String> {
    let path = root.join(".repoctl/config.yaml");
    let mut config = build_config(detected);
    for lang in detected {
        let tools = language_tools(*lang);
        match lang {
            Language::Python => config.tools.python = ToolSelection(tools),
            Language::JavaScript => config.tools.javascript = ToolSelection(tools),
            Language::TypeScript => config.tools.typescript = ToolSelection(tools),
            Language::Rust => config.tools.rust = ToolSelection(tools),
        }
    }
    let yaml = serde_yaml::to_string(&config)
        .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, yaml)?;
    Ok(".repoctl/config.yaml".to_string())
}

/// Write `policies.yaml` tailored to the detected languages.
fn write_policies_yaml(root: &Path, detected: &[Language]) -> Result<String> {
    let path = root.join(".repoctl/policies.yaml");
    let mut policies = Policies::default();
    if detected.len() > 1 {
        policies.architecture.enforce_boundaries = true;
        policies.architecture.reject_circular_dependencies = true;
    }
    let yaml = serde_yaml::to_string(&policies)
        .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, yaml)?;
    Ok(".repoctl/policies.yaml".to_string())
}

/// Write an empty `baseline.json`.
fn write_baseline_json(root: &Path) -> Result<String> {
    let path = root.join(".repoctl/baseline.json");
    let baseline = serde_json::to_string_pretty(&serde_json::json!({
        "version": 1,
        "generated_by": "repoctl",
        "entries": []
    }))
    .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, format!("{baseline}\n"))?;
    Ok(".repoctl/baseline.json".to_string())
}

/// Generate `docs/invariants.md` in the normative format — architecture
/// invariants and review bar.
fn write_invariants_md(root: &Path) -> Result<String> {
    let path = root.join("docs/invariants.md");
    let mut lines: Vec<String> = Vec::new();
    lines.push("# Architecture invariants and review bar".to_string());
    lines.push("".to_string());
    lines.push("Status: normative".to_string());
    lines.push("".to_string());
    lines.push(
        "Enforce rules with types, `src/cli/`, `src/commands/`, `src/policy/`, and CI diff".to_string(),
    );
    lines.push("ratchets first; keep prose here to locate owners or guide review judgment.".to_string());
    lines.push("".to_string());
    lines.push("## Where each rule lives".to_string());
    lines.push("".to_string());
    lines.push("Edit each rule in its single owner; never duplicate.".to_string());
    lines.push("".to_string());
    lines.push("| Topic | Owner | Entry points |".to_string());
    lines.push("|---|---|---|".to_string());
    lines.push(
        "| CLI commands, orchestration | `src/cli/`, `src/commands/` | `repoctl run_command`, `repoctl dispatch` |".to_string(),
    );
    lines.push(
        "| Language detection, adapters, tools | `src/adapters/` | `tools()`, `tasks()`, `source_tasks()` |".to_string(),
    );
    lines.push(
        "| Kaizen rules, baseline, ratchet | `src/kaizen/` | `rules()`, `baseline::load/save`, `ratchet::apply` |".to_string(),
    );
    lines.push(
        "| Git diff parsing, commit gate | `src/git/` | `diff_report()`, `validate_commit_message()` |".to_string(),
    );
    lines.push(
        "| Agent context packet, validation | `src/agent/` | `context::build()`, `report::validate()` |".to_string(),
    );
    lines.push(
        "| Human/JSON/SARIF reporting | `src/report/` | `render_run()`, `render_kaizen()`, `to_sarif()` |".to_string(),
    );
    lines.push(
        "| Configuration schema, loading, migration | `src/config/` | `Config`, `Policies`, `load_config()`, `migrate_yaml_map()` |".to_string(),
    );
    lines.push(
        "| Project scanning, language detection | `src/project/` | `scan()`, `detect_languages()`, `detect_packages()` |".to_string(),
    );
    lines.push(
        "| Error classes, diagnostics, exit codes | `src/error.rs` | `RepoctlError`, `Diagnostic`, `EXIT_*` |".to_string(),
    );
    lines.push("| Canonical shared models | `src/model.rs` | `Project`, `Language`, `Task`, `Tool`, `Diagnostic` |".to_string());
    lines.push("".to_string());
    lines.push("## Core invariants".to_string());
    lines.push("".to_string());
    lines.push("- **Stop instead of hacking.** Never duplicate, mirror, or stack".to_string());
    lines.push(
        "  workarounds around another module's analysis, parser, table, resolver,".to_string(),
    );
    lines.push("  or invariant. Fix the root, or stop and report the gap.".to_string());
    lines.push("- **No forced merging or surface bloat.** Keep distinct concepts".to_string());
    lines.push(
        "  separate. Do not widen `src/` for trivial module-local `const` tables,".to_string(),
    );
    lines.push(
        "  or `pub` types to `pub` for cross-file helpers (prefer free `pub fn`s;".to_string(),
    );
    lines.push(
        "  `pub fn Type::method` on a `pub` type only for dot syntax). Keep".to_string(),
    );
    lines.push("  test-only helpers/oracles in `*_tests.rs`.".to_string());
    lines.push("- **Passive, read-only checks.** `detect`, `inspect`, `doctor`,".to_string());
    lines.push(
        "  `check`, and `verify` must never mutate project files; only `--version`".to_string(),
    );
    lines.push("  probes are used for tool discovery.".to_string());
    lines.push("- **Argument arrays only.** Subprocesses use `Command::new(...).args(...)`;".to_string());
    lines.push("  never shell-interpolated command strings.".to_string());
    lines.push("- **Missing required tools fail.** A required executable that is not on".to_string());
    lines.push("  PATH is a failure (`ErrorClass::MissingTool`, exit 3); optional missing".to_string());
    lines.push(
        "  tools are reported as skipped with a reason, never as passed.".to_string(),
    );
    lines.push("- **No silent baseline mutation.** Baseline refresh is explicit and".to_string());
    lines.push(
        "  reviewable; agents cannot bypass failing checks by editing baselines.".to_string(),
    );
    lines.push("- **No new bespoke caches or hand-rolled keys.** Outside the digest/store".to_string());
    lines.push(
        "  owners below, add no persistent cache, sidecar, `*_DOMAIN` const,".to_string(),
    );
    lines.push("  raw hash derive, or custom key-framing helper for compiler caching.".to_string());
    lines.push("".to_string());
    lines.push("## Canonical owners".to_string());
    lines.push("".to_string());
    lines.push("Check before adding a helper; query live symbols via `cargo doc`.".to_string());
    lines.push("".to_string());
    lines.push("| Concern | Owner | Entry points |".to_string());
    lines.push("|---|---|---|".to_string());
    lines.push(
        "| CLI commands, orchestration | `src/cli/`, `src/commands/` | `repoctl run_command`, `repoctl dispatch` |".to_string(),
    );
    lines.push(
        "| Language detection, adapters, tools | `src/adapters/` | `tools()`, `tasks()`, `source_tasks()` |".to_string(),
    );
    lines.push(
        "| Kaizen rules, baseline, ratchet | `src/kaizen/` | `rules()`, `baseline::load/save`, `ratchet::apply` |".to_string(),
    );
    lines.push(
        "| Git diff parsing, commit gate | `src/git/` | `diff_report()`, `validate_commit_message()` |".to_string(),
    );
    lines.push(
        "| Agent context packet, validation | `src/agent/` | `context::build()`, `report::validate()` |".to_string(),
    );
    lines.push(
        "| Human/JSON/SARIF reporting | `src/report/` | `render_run()`, `render_kaizen()`, `to_sarif()` |".to_string(),
    );
    lines.push(
        "| Configuration schema, loading, migration | `src/config/` | `Config`, `Policies`, `load_config()`, `migrate_yaml_map()` |".to_string(),
    );
    lines.push(
        "| Project scanning, language detection | `src/project/` | `scan()`, `detect_languages()`, `detect_packages()` |".to_string(),
    );
    lines.push(
        "| Error classes, diagnostics, exit codes | `src/error.rs` | `RepoctlError`, `Diagnostic`, `EXIT_*` |".to_string(),
    );
    lines.push("| Canonical shared models | `src/model.rs` | `Project`, `Language`, `Task`, `Tool`, `Diagnostic` |".to_string());
    lines.push("".to_string());
    lines.push("## PR review checklist".to_string());
    lines.push("".to_string());
    lines.push(
        "Judge design first. Leave mechanical syntax, formatting, and visibility".to_string(),
    );
    lines.push(
        "to `cargo fmt`, `cargo clippy`, and CI ratchets (not line-count rules).".to_string(),
    );
    lines.push("".to_string());
    lines.push("1. **New cache/domain?** Reuses `Stage<R>`, `store_v2`, or an existing pruned".to_string());
    lines.push(
        "   cache (no new sidecar or `*_DOMAIN`)?".to_string(),
    );
    lines.push("2. **New hash/key?** Uses the digest/envelope owner; full 256-bit,".to_string());
    lines.push("   framed, tagged, order-honest, `stat`-free, non-zero; version bumped".to_string());
    lines.push("   on input changes?".to_string());
    lines.push("3. **Duplicate or workaround?** Reuses/extends the canonical owner".to_string());
    lines.push(
        "   (fixing roots) instead of copying, mirroring a pass, or force-merging?".to_string(),
    );
    lines.push("4. **New/changed `pub` API?** Minimal (no test-only exports, internal".to_string());
    lines.push(
        "   `pub` widening, or compat shims; old path deleted with its last caller),".to_string(),
    );
    lines.push(
        "   matches style, honest `needs`/`fails`/`///` comments?".to_string(),
    );
    lines.push("5. **New env var/flag/bypass?** Justified (no hidden bypass or".to_string());
    lines.push("   unimplemented `--help` flag), via `src/config/`, in clap schema?".to_string());
    lines.push("6. **Correctness, proof, rent?** Zero soundness bugs or in-diff defects;".to_string());
    lines.push(
        "   complexity pays rent; tests cover it; non-trivial `perf` shows a".to_string(),
    );
    lines.push(
        "   measured before/after win?".to_string(),
    );
    lines.push("".to_string());

    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, lines.join("\n"))?;
    Ok("docs/invariants.md".to_string())
}

/// Generate a brief `AGENTS.md` following the concise format.
fn write_agents_md(root: &Path, detected: &[Language]) -> Result<String> {
    let path = root.join("AGENTS.md");
    let langs: Vec<String> = detected.iter().map(|l| l.as_str().to_string()).collect();
    let langs_list = if langs.is_empty() {
        "none detected".to_string()
    } else {
        langs.join(", ")
    };

    let mut lines: Vec<String> = Vec::new();
    lines.push("# Agent Instructions".to_string());
    lines.push("".to_string());
    lines.push(format!("Languages: {langs_list}"));
    lines.push("".to_string());
    lines.push("## Before changing code".to_string());
    lines.push("1. Run `repoctl agent` and read this file plus `docs/ownership.yaml` and".to_string());
    lines.push("   `docs/invariants.md`.".to_string());
    lines.push("2. Identify affected modules and propose a concise plan.".to_string());
    lines.push("".to_string());
    lines.push("## During implementation".to_string());
    lines.push("- Modify the canonical owner; avoid duplicate implementations.".to_string());
    lines.push("- Add/update tests in `tests/` for behavior changes.".to_string());
    lines.push("- Do not weaken policies or edit baseline files to make checks pass.".to_string());
    lines.push("- Never silently skip missing required tools; report skipped checks honestly.".to_string());
    lines.push("".to_string());
    lines.push("## Before completion".to_string());
    lines.push("1. Run focused tests (`repoctl test --all` or your repo's test command).".to_string());
    lines.push("2. Run `repoctl check` and `repoctl commit-gate -m <message>`.".to_string());
    lines.push("3. Inspect the complete Git diff.".to_string());
    lines.push("4. Report changed files, checks/results, skipped checks, and remaining risks.".to_string());
    lines.push("".to_string());
    lines.push("For broad or release-impacting changes, run `repoctl verify`.".to_string());
    lines.push("".to_string());
    lines.push("---".to_string());
    lines.push("".to_string());
    lines.push("## GitHub issues".to_string());
    lines.push("1. Search existing issues; link if one matches.".to_string());
    lines.push("2. If none: title = conventional-commit summary; body = what/why/how tested/linked issue(s).".to_string());
    lines.push("3. Tags: related issue numbers, or leave empty if none. Publish the issue.".to_string());
    lines.push("".to_string());
    lines.push("Never mutate `.repoctl/` or `baseline.json` directly; use `--refresh`".to_string());
    lines.push("to rebuild the baseline. Never silently skip missing required tools.".to_string());
    lines.push("".to_string());

    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, lines.join("\n"))?;
    Ok("AGENTS.md".to_string())
}

/// Generate `.agents/Skill.md` — brief guide to using repoctl.
fn write_agents_skill_md(root: &Path, detected: &[Language]) -> Result<String> {
    let path = root.join(".agents/Skill.md");
    let langs: Vec<String> = detected.iter().map(|l| l.as_str().to_string()).collect();
    let langs_list = if langs.is_empty() {
        "none detected".to_string()
    } else {
        langs.join(", ")
    };

    let mut lines: Vec<String> = Vec::new();
    lines.push("# repoctl Skill".to_string());
    lines.push("".to_string());
    lines.push(format!("Languages: {langs_list}"));
    lines.push("".to_string());
    lines.push("## Commands".to_string());
    lines.push("- `repoctl init` — write .repoctl/, docs/invariants.md, AGENTS.md".to_string());
    lines.push("- `repoctl detect` — report languages, manifests, workspaces".to_string());
    lines.push("- `repoctl inspect` — summarize structure and active policy".to_string());
    lines.push("- `repoctl doctor` — check required tools".to_string());
    lines.push("- `repoctl check` — format/lint/typecheck + config validation".to_string());
    lines.push("- `repoctl test [--changed|--all]` — run tests".to_string());
    lines.push("- `repoctl build` — build detected targets".to_string());
    lines.push("- `repoctl verify` — full verification gate".to_string());
    lines.push("- `repoctl commit-gate -m <msg>` — validate pending changes".to_string());
    lines.push("- `repoctl kaizen [--refresh]` — quality/hygiene ratchet".to_string());
    lines.push("- `repoctl agent [--validate|--report]` — agent context packet".to_string());
    lines.push("- `repoctl release` — release readiness (no publish)".to_string());
    lines.push("".to_string());
    lines.push("## Workflow".to_string());
    lines.push("1. `repoctl init` once to scaffold".to_string());
    lines.push("2. `repoctl doctor` to confirm required tools".to_string());
    lines.push("3. `repoctl check` then `repoctl test` on every change".to_string());
    lines.push("4. `repoctl commit-gate -m \"feat(scope): subject\"` before commit".to_string());
    lines.push("5. `repoctl verify` before release".to_string());
    lines.push("".to_string());
    lines.push("## GitHub issues".to_string());
    lines.push("1. Search existing issues; link if one matches.".to_string());
    lines.push("2. If none: title = conventional-commit summary; body = what/why/how tested/linked issue(s).".to_string());
    lines.push("3. Tags: related issue numbers, or leave empty if none. Publish the issue.".to_string());
    lines.push("".to_string());
    lines.push("Never mutate `.repoctl/` or `baseline.json` directly; use `--refresh`".to_string());
    lines.push("to rebuild the baseline. Never silently skip missing required tools.".to_string());
    lines.push("".to_string());

    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, lines.join("\n"))?;
    Ok(".agents/Skill.md".to_string())
}

/// Generate `.github/ISSUE_TEMPLATE/config.yml`.
fn write_issue_config_yml() -> Result<String> {
    let path = Path::new(".github/ISSUE_TEMPLATE/config.yml");
    let content = "blank_issues_enabled: false\ncontact_links:\n  - name: GitHub Discussions\n    url: https://github.com/org/repo/discussions\n    about: Please ask and answer questions here.\n";
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, content)?;
    Ok(".github/ISSUE_TEMPLATE/config.yml".to_string())
}

/// Generate `.github/ISSUE_TEMPLATE/bug_report.md`.
fn write_issue_bug_report_md() -> Result<String> {
    let path = Path::new(".github/ISSUE_TEMPLATE/bug_report.md");
    let content = "---\nname: Bug report\nabout: Create a report to help us improve\ntitle: '[BUG] '\nlabels: ['bug']\n---\n\n## What happened\n\n## What you expected to happen\n\n## How to reproduce\n\n## Environment\n- OS:\n- Repoctl version:\n";
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, content)?;
    Ok(".github/ISSUE_TEMPLATE/bug_report.md".to_string())
}

/// Generate `.github/ISSUE_TEMPLATE/feature_request.md`.
fn write_issue_feature_request_md() -> Result<String> {
    let path = Path::new(".github/ISSUE_TEMPLATE/feature_request.md");
    let content = "---\nname: Feature request\nabout: Suggest an idea for this project\ntitle: '[FEATURE] '\nlabels: ['enhancement']\n---\n\n## Is your feature request related to a problem? Please describe.\n\n## Describe the solution you'd like\n\n## Describe alternatives you've considered\n";
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, content)?;
    Ok(".github/ISSUE_TEMPLATE/feature_request.md".to_string())
}

/// Generate `.github/CODEOWNERS` using git config user.name.
fn write_codeowners() -> Result<String> {
    let path = Path::new(".github/CODEOWNERS");
    let owner = git_config_user_name().unwrap_or_else(|_| "userNameofGithubAccount".to_string());
    let content = format!("/.github/ @{}\n", owner);
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, content)?;
    Ok(".github/CODEOWNERS".to_string())
}

/// Read git config user.name.
fn git_config_user_name() -> Result<String> {
    let output = std::process::Command::new("git")
        .args(["config", "user.name"])
        .output()
        .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(crate::error::RepoctlError::Internal(
            "git config user.name not found".to_string(),
        ))
    }
}

/// Generate `PULL_REQUEST_TEMPLATE.md`.
fn write_pull_request_template_md() -> Result<String> {
    let path = Path::new("PULL_REQUEST_TEMPLATE.md");
    let content = "<!-- We're not taking outside pull requests; please open an issue instead. -->\n\n## What and why\n\n<!-- What changed, and the problem it solves. -->\n\nCloses #\n\n## Verification\n\n<!-- Exact commands you ran and their result, e.g. `repoctl check apps/bgrep/` and `repoctl test apps/bgrep/`. -->\n\n```sh\n\n```\n\n## Checklist\n\n- [ ] Focused regression test added (for bug fixes).\n- [ ] `repoctl check`, focused `repoctl test` and `repoctl lint` pass on the code I touched.\n- [ ] No local paths, machine names, secrets or generated files (stores, build outputs, logs) in the diff.\n";
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, content)?;
    Ok("PULL_REQUEST_TEMPLATE.md".to_string())
}

/// Generate `.github/SECURITY.md`.
fn write_security_md() -> Result<String> {
    let path = Path::new(".github/SECURITY.md");
    let content = "# Security Policy\n\n## Supported Versions\n\n| Version | Supported          |\n|---------|--------------------|\n| 0.1.x   | :white_check_mark: |\n\n## Reporting a Vulnerability\n\nPlease open an issue describing the vulnerability, or email the maintainer directly. Do not disclose publicly until the issue has been triaged.\n";
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, content)?;
    Ok(".github/SECURITY.md".to_string())
}

/// Generate `.github/workflows/ratchet-diff.yml`.
fn write_ratchet_diff_yml() -> Result<String> {
    let path = Path::new(".github/workflows/ratchet-diff.yml");
    let content = r#"name: Ratchet diff

on:
  push:
    branches: [ main ]
  pull_request:
    types: [opened, synchronize, reopened, ready_for_review]
    paths:
      - "std/**"
      - "compiler/**"
      - "apps/bdev/**"
      - "pkg/binfmt/**"
      - "pkg/core/**"
      - "pkg/tar/**"
      - "pkg/verify/**"
      - "blood-lint.json"
      - ".github/actions/build-bdev/**"
      - "tools/build-bdev.sh"
      - ".github/workflows/ratchet-diff.yml"
      - ".github/release/lib.sh"
      - ".github/release/seed.json"
      - ".github/release/seed.sh"
  push:
    branches: [dev]
    paths:
      - "std/**"
      - "compiler/**"
      - "apps/bdev/**"
      - "pkg/binfmt/**"
      - "pkg/core/**"
      - "pkg/tar/**"
      - "pkg/verify/**"
      - "blood-lint.json"
      - ".github/actions/build-bdev/**"
      - "tools/build-bdev.sh"
      - ".github/workflows/ratchet-diff.yml"
      - ".github/release/lib.sh"
      - ".github/release/seed.json"
      - ".github/release/seed.sh"
  merge_group:
  workflow_call:
    inputs:
      base_ref:
        description: "Base Git ref to diff against (defaults to the event base commit)"
        required: false
        type: string
        default: ""
      head_ref:
        description: "Head Git ref to inspect (defaults to HEAD)"
        required: false
        type: string
        default: ""
      shadow:
        description: "Report regressions without failing the job (exit 2 errors still fail)"
        required: false
        type: boolean
        default: true
  workflow_dispatch:
    inputs:
      base_ref:
        description: "Base Git ref to diff against"
        required: false
        type: string
        default: "origin/dev"
      shadow:
        description: "Report regressions without failing the job"
        required: false
        type: boolean
        default: true

permissions:
  contents: read

concurrency:
  group: ratchet-diff-${{ github.workflow }}-${{ github.event_name }}-${{ github.ref }}
  cancel-in-progress: ${{ github.event_name == 'pull_request' }}

jobs:
  ratchet-diff:
    name: ratchet-diff (${{ matrix.ratchet }})
    if: (github.event.repository.private || github.repository == 'anomalyco/blood') && (github.event_name != 'pull_request' || !github.event.pull_request.draft)
    strategy:
      fail-fast: false
      matrix:
        include:
          - ratchet: std-silent-clone
            runs_on: ubuntu-latest
          - ratchet: lint
            runs_on: blacksmith-8vcpu-ubuntu-2404
    runs-on: ${{ matrix.runs_on }}
    timeout-minutes: 20
    steps:
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0
        with:
          fetch-depth: 0
          persist-credentials: false

      - name: Ensure jq is installed
        run: |
          set -eu
          if ! command -v jq >/dev/null 2>&1; then
            sudo apt-get update
            sudo apt-get install -y jq
          fi

      - name: Build blood-dev from this checkout
        id: bdev
        uses: ./.github/actions/build-bdev
        with:
          token: ${{ github.token }}

      - name: Run merge-base ratchet diff
        id: run
        env:
          BLOOD_STD_STORE: "0"
          BDEV: ${{ steps.bdev.outputs.binary }}
          SEED_BLOOD: ${{ steps.bdev.outputs.seed-blood }}
          RATCHET: ${{ matrix.ratchet }}
          EVENT_NAME: ${{ github.event_name }}
          INPUT_BASE_REF: ${{ inputs.base_ref }}
          INPUT_HEAD_REF: ${{ inputs.head_ref }}
          INPUT_SHADOW: ${{ inputs.shadow }}
          PR_BASE_SHA: ${{ github.event.pull_request.base.sha }}
          PR_HEAD_SHA: ${{ github.event.pull_request.head.sha }}
          MG_BASE_SHA: ${{ github.event.merge_group.base_sha }}
          PUSH_BEFORE: ${{ github.event.before }}
        run: |
          set -euo pipefail
          echo "has_report=false" >> "$GITHUB_OUTPUT"

          head="${INPUT_HEAD_REF:-HEAD}"
          base="$INPUT_BASE_REF"
          if [ -z "$base" ]; then
            case "$EVENT_NAME" in
              pull_request)
                if [ "$head" = "HEAD" ] \
                  && [ -n "$PR_HEAD_SHA" ] \
                  && [ "$(git rev-parse --verify -q HEAD^2 2>/dev/null || true)" = "$PR_HEAD_SHA" ] \
                  && [ -z "$(git rev-parse --verify -q HEAD^3 2>/dev/null || true)" ] \
                  && head_p1=$(git rev-parse --verify -q HEAD^1 2>/dev/null); then
                  base="$head_p1"
                else
                  base="$PR_BASE_SHA"
                fi
                ;;
              merge_group) base="$MG_BASE_SHA" ;;
              push)
                case "$PUSH_BEFORE" in
                  ""|0000000000000000000000000000000000000000)
                    echo "Initial branch creation has no previous commit; skipping ratchet-diff."
                    printf '### Ratchet diff (%s)\n\nSkipped: initial branch creation (no previous commit).\n' "$RATCHET" >> "$GITHUB_STEP_SUMMARY"
                    exit 0
                    ;;
                  *)
                    if ! git cat-file -e "${PUSH_BEFORE}^{commit}" 2>/dev/null; then
                      git fetch --no-tags --no-recurse-submodules origin "$PUSH_BEFORE" >/dev/null 2>&1 || true
                    fi
                    if ! git cat-file -e "${PUSH_BEFORE}^{commit}" 2>/dev/null; then
                      echo "::error::push before commit is not reachable; refusing to substitute HEAD~1"
                      exit 2
                    fi
                    base="$PUSH_BEFORE"
                    ;;
                esac
                ;;
              *) base="origin/dev" ;;
            esac
          fi

          shadow="${INPUT_SHADOW:-true}"
          report="$RUNNER_TEMP/ratchet-diff-${RATCHET}.json"
          case "$RATCHET" in
            std-silent-clone)
              args=(ci ratchet-diff --base "$base" --head "$head" --ratchet std-silent-clone --json)
              ;;
            lint)
              args=(
                ci ratchet-diff
                --base "$base"
                --head "$head"
                --ratchet lint
                --blood "$SEED_BLOOD"
                --scope std
                --scope compiler
                --scope pkg/core
                --include-advice
                --json
              )
              ;;
            *)
              echo "::error::unsupported ratchet '$RATCHET'"
              exit 2
              ;;
          esac
          if [ "$shadow" = "true" ]; then
            args+=(--shadow)
          fi

          rc=0
          "$BDEV" "${args[@]}" > "$report" || rc=$?
          if [ "$rc" -ne 0 ] && [ "$rc" -ne 1 ]; then
            echo "::error::blood-dev ci ratchet-diff failed with exit code $rc"
            exit "$rc"
          fi

          jq -se --arg expected_rule "$RATCHET" '
            def is_nat: type == "number" and . >= 0 and floor == .;
            length == 1
            and (.[0] |
              type == "object"
              and (.mode == "shadow" or .mode == "enforce")
              and (.status == "pass" or .status == "shadow-fail" or .status == "fail")
              and (.report |
                type == "object"
                and (.rule == $expected_rule and (.rule | test("^[A-Za-z0-9._-]+$")))
                and (.base_sha | type == "string" and test("^[0-9a-f]{7,64}$"))
                and (.changed_files | is_nat)
                and (.base_total | is_nat)
                and (.head_total | is_nat)
                and (.added | is_nat)
                and (.resolved | is_nat)
                and (.regressions | type == "array" and all(
                  type == "object"
                  and (.file | type == "string")
                  and (.line | is_nat)
                  and (.rule | type == "string")
                  and (.definition | type == "string")
                  and (.occurrence | is_nat)
                  and (.message | type == "string")
                ))
              )
            )
          ' "$report" >/dev/null || {
            echo "::error::ratchet-diff produced an invalid or incomplete JSON report"
            exit 2
          }
          echo "has_report=true" >> "$GITHUB_OUTPUT"

          mode=$(jq -r '.mode' "$report")
          status=$(jq -r '.status' "$report")
          rule=$(jq -r '.report.rule' "$report")
          base_sha=$(jq -r '.report.base_sha[0:10]' "$report")
          changed=$(jq -r '.report.changed_files' "$report")
          base_total=$(jq -r '.report.base_total' "$report")
          head_total=$(jq -r '.report.head_total' "$report")
          added=$(jq -r '.report.added' "$report")
          resolved=$(jq -r '.report.resolved' "$report")

          {
            printf '### Ratchet diff (%s)\n\n' "$rule"
            printf '| Mode | Status | Merge base | Changed files | Base -> Head | Added | Resolved |\n'
            printf '| --- | --- | --- | ---: | ---: | ---: | ---: |\n'
            printf '| %s | %s | %s | %s | %s -> %s | %s | %s |\n' \
              "$mode" "$status" "$base_sha" "$changed" "$base_total" "$head_total" "$added" "$resolved"
            if [ "$added" -gt 0 ]; then
              printf '\n#### New findings\n\n'
              jq -r '
                def clean: gsub("[\\r\\n\\t]+"; " ") | gsub("`"; "'\''") | gsub("<"; "&lt;") | gsub(">"; "&gt;");
                .report.regressions[]
                | "- `\(.file | clean):\(.line | clean)` [`\(.rule | clean)`] `\(.definition | clean)` (occurrence \(.occurrence)): \(.message | clean)"
              ' "$report"
            fi
          } >> "$GITHUB_STEP_SUMMARY"

          printf 'ratchet-diff: rule=%s mode=%s status=%s base=%s changed=%s total=%s->%s added=%s resolved=%s\n' \
            "$rule" "$mode" "$status" "$base_sha" "$changed" "$base_total" "$head_total" "$added" "$resolved"

          if [ "$status" = "shadow-fail" ]; then
            echo "::warning::ratchet-diff ($rule) shadow-fail: $added new finding(s) vs $base_sha"
          fi

          exit "$rc"

      - name: Upload ratchet-diff JSON report
        if: always() && steps.run.outputs.has_report == 'true'
        uses: actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02 # v4
        with:
          name: ratchet-diff-${{ matrix.ratchet }}
          path: ${{ runner.temp }}/ratchet-diff-${{ matrix.ratchet }}.json
          retention-days: 14
          if-no-files-found: ignore
"#;
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, content)?;
    Ok(".github/workflows/ratchet-diff.yml".to_string())
}

/// Generate `.github/workflows/ci.yml`.
fn write_ci_yml() -> Result<String> {
    let path = Path::new(".github/workflows/ci.yml");
    let content = "# Generated by repoctl init\nname: CI\n\non:\n  push:\n    branches: [ main ]\n  pull_request:\n    branches: [ main ]\n\njobs:\n  check:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - name: Run repoctl check\n        run: cargo run -- check\n      - name: Run repoctl test\n        run: cargo run -- test\n";
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, content)?;
    Ok(".github/workflows/ci.yml".to_string())
}

pub fn init(root: &Path, force: bool, format: OutputFormat, quiet: bool) -> Result<i32> {
    // Require a Git repository before initializing.
    if !root.join(".git").exists() && !root.join(".git").is_file() {
        return Err(crate::error::RepoctlError::Configuration(
            "init requires a Git repository (.git not found in current directory). "
                .to_string()
                + "Run 'git init' first.",
        ));
    }

    // Detect languages and packages from the current directory tree.
    let detect_config = Config {
        version: 1,
        project: crate::config::schema::ProjectConfig {
            name: None,
            languages: LanguagesSetting::Auto("auto".to_string()),
        },
        detection: DetectionConfig {
            enabled: true,
            supported: Language::ALL.to_vec(),
            monorepo: true,
            classify_generated: true,
        },
        paths: PathsConfig {
            source: AutoOrPaths::default(),
            tests: AutoOrPaths::default(),
            exclude: default_excludes(),
        },
        tools: Default::default(),
        agents: Default::default(),
        workflow: Default::default(),
        exceptions: Vec::new(),
    };
    let project = project::detect(root, &detect_config)?;
    let detected: Vec<Language> = project.detected_languages();

    // Files to create, in order.
    let files: Vec<(&str, Box<dyn Fn(&Path, &[Language]) -> Result<String>>)> = vec![
        (
            ".repoctl/config.yaml",
            Box::new(|root, detected| write_config_yaml(root, detected)),
        ),
        (
            ".repoctl/policies.yaml",
            Box::new(|root, detected| write_policies_yaml(root, detected)),
        ),
        (
            ".repoctl/baseline.json",
            Box::new(|root, _| write_baseline_json(root)),
        ),
        (
            "docs/invariants.md",
            Box::new(|root, _detected| write_invariants_md(root)),
        ),
        (
            "AGENTS.md",
            Box::new(|root, detected| write_agents_md(root, detected)),
        ),
        (
            ".agents/Skill.md",
            Box::new(|root, detected| write_agents_skill_md(root, detected)),
        ),
        (
            ".github/ISSUE_TEMPLATE/config.yml",
            Box::new(|_root, _detected| write_issue_config_yml()),
        ),
        (
            ".github/ISSUE_TEMPLATE/bug_report.md",
            Box::new(|_root, _detected| write_issue_bug_report_md()),
        ),
        (
            ".github/ISSUE_TEMPLATE/feature_request.md",
            Box::new(|_root, _detected| write_issue_feature_request_md()),
        ),
        (
            ".github/CODEOWNERS",
            Box::new(|_root, _detected| write_codeowners()),
        ),
        (
            "PULL_REQUEST_TEMPLATE.md",
            Box::new(|_root, _detected| write_pull_request_template_md()),
        ),
        (
            ".github/SECURITY.md",
            Box::new(|_root, _detected| write_security_md()),
        ),
        (
            ".github/workflows/ratchet-diff.yml",
            Box::new(|_root, _detected| write_ratchet_diff_yml()),
        ),
        (
            ".github/workflows/ci.yml",
            Box::new(|_root, _detected| write_ci_yml()),
        ),
    ];

    // Check for existing files before writing anything.
    let mut conflicts: Vec<String> = Vec::new();
    for (path, _) in &files {
        if root.join(path).exists() && !force {
            conflicts.push(path.to_string());
        }
    }

    if !conflicts.is_empty() && !force {
        let msg = format!(
            "init aborted: existing files preserved (use --force to overwrite): {}",
            conflicts.join(", ")
        );
        return Err(crate::error::RepoctlError::Configuration(msg));
    }

    let mut created: Vec<String> = Vec::new();
    for (_path, writer) in &files {
        let name = writer(root, &detected)?;
        created.push(name.to_string());
    }

    match format {
        OutputFormat::Json => {
            #[derive(serde::Serialize)]
            struct Report {
                root: String,
                created: Vec<String>,
                conflicts: Vec<String>,
                preserved: Vec<String>,
                detected_languages: Vec<String>,
            }
            emit(
                serde_json::to_string_pretty(&Report {
                    root: root.to_string_lossy().to_string(),
                    created,
                    conflicts: Vec::new(),
                    preserved: Vec::new(),
                    detected_languages: detected
                        .iter()
                        .map(|l| l.as_str().to_string())
                        .collect(),
                })
                .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?,
                quiet,
            );
        }
        OutputFormat::Sarif | OutputFormat::Human => {
            let mut lines = vec![format!("Initialized repoctl in {}", root.display())];
            if !created.is_empty() {
                lines.push("  created:".to_string());
                for p in &created {
                    lines.push(format!("    - {p}"));
                }
            }
            if !detected.is_empty() {
                lines.push("  detected languages:".to_string());
                for lang in &detected {
                    lines.push(format!("    - {}", lang.as_str()));
                }
            }
            emit(lines.join("\n"), quiet);
        }
    }

    Ok(EXIT_OK)
}