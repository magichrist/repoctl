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

/// Generate `docs/invariants.md` based on detected languages.
fn write_invariants_md(root: &Path, detected: &[Language]) -> Result<String> {
    let path = root.join("docs/invariants.md");
    let mut lines: Vec<String> = Vec::new();
    lines.push("# Repository Invariants".to_string());
    lines.push("".to_string());
    lines.push(
        "Executable invariants checked by repoctl (see plans/06-kaizen.md and".to_string(),
    );
    lines.push(
        "plans/05-configuration.md). Each has a stable rule ID and is enforced by".to_string(),
    );
    lines.push(
        "the policy engine during check, verify, and commit-gate.".to_string(),
    );
    lines.push("".to_string());

    if detected.contains(&Language::Python) {
        lines.push("## Python".to_string());
        lines.push("- [INV-PY-001] forbid shell execution: Command.new(sh) and".to_string());
        lines.push(
            "  Command.new(bash) are prohibited in Python source. Use".to_string(),
        );
        lines.push(
            "  subprocess.run with argument lists instead.".to_string(),
        );
        lines.push("- [INV-PY-002] require type hints: public functions must have".to_string());
        lines.push(
            "  parameter and return type annotations.".to_string(),
        );
        lines.push(
            "- [INV-PY-003] forbid bare except: except: without an exception".to_string(),
        );
        lines.push(
            "  type is prohibited; use except Exception: or a specific type.".to_string(),
        );
        lines.push("".to_string());
    }
    if detected.contains(&Language::JavaScript) || detected.contains(&Language::TypeScript) {
        lines.push("## JavaScript / TypeScript".to_string());
        lines.push(
            "- [INV-JS-001] forbid shell execution: child_process.exec with".to_string(),
        );
        lines.push(
            "  string interpolation is prohibited. Use execFile with argument lists.".to_string(),
        );
        lines.push(
            "- [INV-JS-002] forbid eval and Function constructor: dynamic code".to_string(),
        );
        lines.push("  evaluation is prohibited.".to_string());
        if detected.contains(&Language::TypeScript) {
            lines.push(
                "- [INV-TS-001] forbid any on public APIs: exported functions".to_string(),
            );
            lines.push("  and types must have explicit type annotations.".to_string());
            lines.push(
                "- [INV-TS-002] require tsconfig.json strict mode: strict: true".to_string(),
            );
            lines.push(
                "  must be set in tsconfig.json.".to_string(),
            );
        }
        lines.push("".to_string());
    }
    if detected.contains(&Language::Rust) {
        lines.push("## Rust".to_string());
        lines.push("- [INV-RS-001] forbid shell execution: Command.new(sh) and".to_string());
        lines.push(
            "  Command.new(bash) are prohibited. Use Command.new with".to_string(),
        );
        lines.push(
            "  argument arrays directly.".to_string(),
        );
        lines.push(
            "- [INV-RS-002] forbid unwrap() in library code: library crates must".to_string(),
        );
        lines.push(
            "  propagate errors with ? or return Result; unwrap is only".to_string(),
        );
        lines.push(
            "  allowed in main, tests, and #[cfg(test)] code.".to_string(),
        );
        lines.push("- [INV-RS-003] require Cargo.toml]: a Cargo.toml manifest must".to_string());
        lines.push("  exist at the crate root.".to_string());
        lines.push("".to_string());
    }

    lines.push("## Cross-language".to_string());
    lines.push("- [INV-ALL-001] no secrets in source: API keys, tokens, private keys,".to_string());
    lines.push(
        "  and secrets must not be committed to source. Use environment variables".to_string(),
    );
    lines.push("  or a secret store.".to_string());
    lines.push(
        "- [INV-ALL-002] no prohibited binaries: compiled artifacts (.o, .so,".to_string(),
    );
    lines.push(
        "  .dylib, .dll, .exe, .wasm, .pyc, .class) must not be".to_string(),
    );
    lines.push("  committed to source.".to_string());
    lines.push(
        "- [INV-ALL-003] require AGENTS.md: an AGENTS.md file must exist at".to_string(),
    );
    lines.push(
        "  the repository root with agent instructions.".to_string(),
    );
    lines.push("- [INV-ALL-004] conventional commits: commit messages must follow".to_string());
    lines.push("  type(scope): subject format (see AGENTS.md for details).".to_string());
    lines.push("".to_string());

    lines.push("## Exceptions".to_string());
    lines.push("Exceptions to an invariant require a scoped entry in".to_string());
    lines.push(".repoctl/policies.yaml with rule ID, path, reason, owner,".to_string());
    lines.push("and optional expiry.".to_string());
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
    lines.push(
        "- Do not weaken policies or edit baseline files to make checks pass.".to_string(),
    );
    lines.push(
        "- Never silently skip missing required tools; report skipped checks honestly.".to_string(),
    );
    lines.push("".to_string());
    lines.push("## Before completion".to_string());
    lines.push(
        "1. Run focused tests (repoctl test --all or your repo's test command).".to_string(),
    );
    lines.push(
        "2. Run repoctl check and repoctl commit-gate -m <message>.".to_string(),
    );
    lines.push("3. Inspect the complete Git diff.".to_string());
    lines.push(
        "4. Report changed files, checks/results, skipped checks, and remaining risks.".to_string(),
    );
    lines.push("".to_string());
    lines.push(
        "For broad or release-impacting changes, run repoctl verify.".to_string(),
    );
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
    lines.push(
        "- Body (optional): one blank line after the subject, then explain what".to_string(),
    );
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
    lines.push(
        "Follow the title with a blank line and a description covering:".to_string(),
    );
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
    lines.push(
        "Honor the optional custom task order in verification gates so teams".to_string(),
    );
    lines.push("can define their own gate sequences.".to_string());
    lines.push("".to_string());
    lines.push("- Reorders tasks by workflow name before topological sort.".to_string());
    lines.push("- Unknown workflow names fall back to built-in defaults.".to_string());
    lines.push("- Added tests covering order, cycle detection, and fallback.".to_string());
    lines.push("".to_string());
    lines.push("Fixes #12".to_string());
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
    lines.push(
        "- [ ] Policies / baseline were not weakened to make checks pass.".to_string(),
    );
    lines.push(
        "- [ ] Tests were added or updated for the behavior change.".to_string(),
    );
    lines.push("- [ ] Complete Git diff was inspected.".to_string());
    lines.push("- [ ] PR title and body follow the format above.".to_string());
    lines.push("".to_string());
    lines.push("## How to create a pull request".to_string());
    lines.push("".to_string());
    lines.push("1. Create a feature branch from the default branch:".to_string());
    lines.push("   ```sh".to_string());
    lines.push("   git checkout main".to_string());
    lines.push("   git pull".to_string());
    lines.push("   git checkout -b feat/your-feature-name".to_string());
    lines.push("   ```".to_string());
    lines.push(
        "2. Implement your change, following the During implementation section above.".to_string(),
    );
    lines.push("3. Commit with a conventional message:".to_string());
    lines.push("   ```sh".to_string());
    lines.push("   git add -A".to_string());
    lines.push("   git commit -m feat(scope): your subject".to_string());
    lines.push("   ```".to_string());
    lines.push("4. Push the branch:".to_string());
    lines.push("   ```sh".to_string());
    lines.push("   git push origin feat/your-feature-name".to_string());
    lines.push("   ```".to_string());
    lines.push("5. Open a pull request against the default branch.".to_string());
    lines.push("6. Fill in the PR title and body using the format above.".to_string());
    lines.push("7. Complete the PR checklist and request review.".to_string());
    lines.push("".to_string());
    lines.push("## How to pull / update a branch".to_string());
    lines.push("".to_string());
    lines.push(
        "To update your feature branch with the latest default branch:".to_string(),
    );
    lines.push("".to_string());
    lines.push("   ```sh".to_string());
    lines.push("   git checkout main".to_string());
    lines.push("   git pull".to_string());
    lines.push("   git checkout feat/your-feature-name".to_string());
    lines.push("   git merge main   # or: git rebase main".to_string());
    lines.push("   ```".to_string());
    lines.push(
        "Resolve any conflicts, re-run the test suite, then push again.".to_string(),
    );
    lines.push("".to_string());

    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(&path, lines.join("\n"))?;
    Ok("AGENTS.md".to_string())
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
        (".repoctl/baseline.json", Box::new(|root, _| write_baseline_json(root))),
        (
            "docs/invariants.md",
            Box::new(|root, detected| write_invariants_md(root, detected)),
        ),
        ("AGENTS.md", Box::new(|root, detected| write_agents_md(root, detected))),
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
