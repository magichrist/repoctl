//! `repoctl init` — initialize a repository for repoctl management.
//!
//! Detects languages and tooling from the current directory tree, then writes
//! `.repoctl/config.yaml`, `.repoctl/policies.yaml`, `.repoctl/baseline.json`,
//! `docs/invariants.md`, and `AGENTS.md`. Existing files are preserved unless
//! `--force` is given.

use std::collections::BTreeMap;
use std::path::Path;

use crate::commands::emit;
use crate::config::schema::{
    default_excludes, AutoOrPaths, Config, DetectionConfig, LanguagesSetting, PathsConfig,
    Policies, ToolSelection,
};
use crate::error::{Result, EXIT_OK};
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
    std::fs::write(&path, yaml)?;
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
    std::fs::write(&path, yaml)?;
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
    std::fs::write(&path, format!("{baseline}\n"))?;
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
        "Enforce rules with types, `src/cli/`, `src/commands/`, `src/policy/`, and CI diff"
            .to_string(),
    );
    lines.push(
        "ratchets first; keep prose here to locate owners or guide review judgment.".to_string(),
    );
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
    lines.push("| Error classes, diagnostics, exit codes | `src/error.rs` | `RepoctlError`, `Diagnostic`, `EXIT_*` |".to_string());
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
    lines.push("  `pub fn Type::method` on a `pub` type only for dot syntax). Keep".to_string());
    lines.push("  test-only helpers/oracles in `*_tests.rs`.".to_string());
    lines.push("- **Passive, read-only checks.** `detect`, `inspect`, `doctor`,".to_string());
    lines.push(
        "  `check`, and `verify` must never mutate project files; only `--version`".to_string(),
    );
    lines.push("  probes are used for tool discovery.".to_string());
    lines.push(
        "- **Argument arrays only.** Subprocesses use `Command::new(...).args(...)`;".to_string(),
    );
    lines.push("  never shell-interpolated command strings.".to_string());
    lines.push(
        "- **Missing required tools fail.** A required executable that is not on".to_string(),
    );
    lines.push(
        "  PATH is a failure (`ErrorClass::MissingTool`, exit 3); optional missing".to_string(),
    );
    lines.push("  tools are reported as skipped with a reason, never as passed.".to_string());
    lines.push("- **No silent baseline mutation.** Baseline refresh is explicit and".to_string());
    lines.push(
        "  reviewable; agents cannot bypass failing checks by editing baselines.".to_string(),
    );
    lines.push(
        "- **No new bespoke caches or hand-rolled keys.** Outside the digest/store".to_string(),
    );
    lines.push("  owners below, add no persistent cache, sidecar, `*_DOMAIN` const,".to_string());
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
    lines.push("| Error classes, diagnostics, exit codes | `src/error.rs` | `RepoctlError`, `Diagnostic`, `EXIT_*` |".to_string());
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
    lines.push(
        "1. **New cache/domain?** Reuses `Stage<R>`, `store_v2`, or an existing pruned".to_string(),
    );
    lines.push("   cache (no new sidecar or `*_DOMAIN`)?".to_string());
    lines.push("2. **New hash/key?** Uses the digest/envelope owner; full 256-bit,".to_string());
    lines
        .push("   framed, tagged, order-honest, `stat`-free, non-zero; version bumped".to_string());
    lines.push("   on input changes?".to_string());
    lines.push("3. **Duplicate or workaround?** Reuses/extends the canonical owner".to_string());
    lines.push(
        "   (fixing roots) instead of copying, mirroring a pass, or force-merging?".to_string(),
    );
    lines.push("4. **New/changed `pub` API?** Minimal (no test-only exports, internal".to_string());
    lines.push(
        "   `pub` widening, or compat shims; old path deleted with its last caller),".to_string(),
    );
    lines.push("   matches style, honest `needs`/`fails`/`///` comments?".to_string());
    lines.push("5. **New env var/flag/bypass?** Justified (no hidden bypass or".to_string());
    lines.push("   unimplemented `--help` flag), via `src/config/`, in clap schema?".to_string());
    lines.push(
        "6. **Correctness, proof, rent?** Zero soundness bugs or in-diff defects;".to_string(),
    );
    lines.push("   complexity pays rent; tests cover it; non-trivial `perf` shows a".to_string());
    lines.push("   measured before/after win?".to_string());
    lines.push("".to_string());

    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(&path, lines.join("\n"))?;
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
    lines.push(format!("Detected languages: {langs_list}").to_string());
    lines.push("".to_string());
    lines.push("## Before changing code".to_string());
    lines.push("1. Run repoctl agent and read this file plus docs/ownership.yaml and".to_string());
    lines.push("   docs/invariants.md.".to_string());
    lines.push("2. Identify affected modules and propose a concise plan.".to_string());
    lines.push("".to_string());
    lines.push("## During implementation".to_string());
    lines.push("- Modify the canonical owner; avoid duplicate implementations.".to_string());
    lines.push("- Add/update tests in tests/ for behavior changes.".to_string());
    lines.push("- Do not weaken policies or edit baseline files to make checks pass.".to_string());
    lines.push(
        "- Never silently skip missing required tools; report skipped checks honestly.".to_string(),
    );
    lines.push("".to_string());
    lines.push("## Before completion".to_string());
    lines
        .push("1. Run focused tests (repoctl test --all or your repo's test command).".to_string());
    lines.push("2. Run repoctl check and repoctl commit-gate -m <message>.".to_string());
    lines.push("3. Inspect the complete Git diff.".to_string());
    lines.push(
        "4. Report changed files, checks/results, skipped checks, and remaining risks.".to_string(),
    );
    lines.push("".to_string());
    lines.push("For broad or release-impacting changes, run repoctl verify.".to_string());
    lines.push("".to_string());
    lines.push("---".to_string());
    lines.push("".to_string());
    lines.push("## Commit message format".to_string());
    lines.push("".to_string());
    lines.push("Use conventional commits:".to_string());
    lines.push("".to_string());
    lines.push("type(scope): subject".to_string());
    lines.push("".to_string());
    lines.push("- type: one of feat, fix, docs, style, refactor, perf,".to_string());
    lines.push("  test, build, ci, chore, revert.".to_string());
    lines.push("- scope: the affected area.".to_string());
    lines.push("- subject: imperative mood, max 72 characters, no trailing period.".to_string());
    lines
        .push("- Body (optional): one blank line after the subject, then explain what".to_string());
    lines.push("  changed and why.".to_string());
    lines.push("".to_string());
    lines.push("Examples:".to_string());
    lines.push("feat(cli): add --changed flag to test command".to_string());
    lines.push("fix(policy): resolve lifetime bug in brace matcher".to_string());
    lines.push("docs(agents): document PR checklist and commit format".to_string());
    lines.push("".to_string());
    lines.push("## Pull request message format".to_string());
    lines.push("".to_string());
    lines.push("Use the same conventional-commit style as the title:".to_string());
    lines.push("".to_string());
    lines.push("type(scope): subject".to_string());
    lines.push("".to_string());
    lines.push("Follow the title with a blank line and a description covering:".to_string());
    lines.push("- What the PR changes.".to_string());
    lines.push("- Why it changes it.".to_string());
    lines.push(
        "- How it was tested (repoctl test, repoctl check, repoctl commit-gate).".to_string(),
    );
    lines.push("- Any linked issue.".to_string());
    lines.push("".to_string());
    lines.push("Example PR title:".to_string());
    lines.push("feat(gates): honor workflow task ordering".to_string());
    lines.push("".to_string());
    lines.push("Example PR body:".to_string());
    lines.push("Honor the optional custom task order in verification gates so teams".to_string());
    lines.push("can define their own gate sequences.".to_string());
    lines.push("".to_string());
    lines.push("- Reorders tasks by workflow name before topological sort.".to_string());
    lines.push("- Unknown workflow names fall back to built-in defaults.".to_string());
    lines.push("- Added tests covering order, cycle detection, and fallback.".to_string());
    lines.push("".to_string());
    lines.push("Fixes #12".to_string());
    lines.push("".to_string());
    lines.push("## GitHub issues".to_string());
    lines.push("".to_string());
    lines.push("1. Search existing issues for the repo; if one matches, link it.".to_string());
    lines.push("2. If none exists, open one with:".to_string());
    lines.push("   - Title: conventional-commit style summary".to_string());
    lines.push("   - Body: what, why, how tested, linked issue(s)".to_string());
    lines.push("   - Tags: related issue numbers, or leave empty if none".to_string());
    lines.push("3. Publish the issue.".to_string());
    lines.push("".to_string());
    lines.push("## PR checklist".to_string());
    lines.push("".to_string());
    lines.push("Before opening a pull request, confirm every item:".to_string());
    lines.push("".to_string());
    lines.push("- [ ] Branch is based on the latest default branch.".to_string());
    lines.push("- [ ] Commit messages follow type(scope): subject format.".to_string());
    lines.push(
        "- [ ] Test suite passes (repoctl test --all or your repo's test command).".to_string(),
    );
    lines.push("- [ ] repoctl check passes on the changed code.".to_string());
    lines.push("- [ ] repoctl commit-gate -m <message> passes.".to_string());
    lines.push("- [ ] Policies / baseline were not weakened to make checks pass.".to_string());
    lines.push("- [ ] Tests were added or updated for the behavior change.".to_string());
    lines.push("- [ ] Complete Git diff was inspected.".to_string());
    lines.push("- [ ] PR title and body follow the format above.".to_string());
    lines.push("".to_string());
    lines.push("## How to create a pull request".to_string());
    lines.push("".to_string());
    lines.push("1. `git checkout main && git pull && git checkout -b feat/your-name`".to_string());
    lines.push("2. Implement, then `git add -A && git commit -m feat(scope): subject`".to_string());
    lines.push("3. `git push origin feat/your-name`".to_string());
    lines.push(
        "4. Open a PR against the default branch; fill title/body per the format above."
            .to_string(),
    );
    lines.push("5. Complete the PR checklist and request review.".to_string());
    lines.push("".to_string());
    lines.push("## How to pull / update a branch".to_string());
    lines.push("".to_string());
    lines.push("1. `git checkout main && git pull`".to_string());
    lines.push(
        "2. `git checkout feat/your-name && git merge main` (or `git rebase main`)".to_string(),
    );
    lines.push("3. Resolve conflicts, re-run tests, push again.".to_string());
    lines.push("".to_string());

    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(&path, lines.join("\n"))?;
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
    std::fs::write(&path, lines.join("\n"))?;
    Ok(".agents/Skill.md".to_string())
}

pub fn init(root: &Path, force: bool, format: OutputFormat, quiet: bool) -> Result<i32> {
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
                    detected_languages: detected.iter().map(|l| l.as_str().to_string()).collect(),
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
