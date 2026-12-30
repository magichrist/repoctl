//! Generated starter files for `repoctl init`.

use std::path::Path;

use crate::commands::gates::release::detected_versions;
use crate::config::schema::{
    default_excludes, default_prohibited_files, AutoOrPaths, Config, DetectionConfig,
    LanguagesSetting, PathsConfig, Policies, ProjectConfig, ToolSelection,
};
use crate::error::{RepoctlError, Result};
use crate::kaizen::baseline;
use crate::model::{Finding, Language, Project};

use super::common::{coverage_globs, source_roots};

pub(crate) struct InitContext<'a> {
    pub root: &'a Path,
    pub project: &'a Project,
    pub detected: &'a [Language],
    pub owner: &'a str,
    pub name: &'a str,
}

fn write_file(root: &Path, rel: &str, content: &str) -> Result<String> {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    Ok(rel.to_string())
}

fn language_tools(language: Language) -> ToolSelection {
    let entries: &[(&str, &str)] = match language {
        Language::Python => &[
            ("formatter", "ruff"),
            ("linter", "ruff"),
            ("typechecker", "pyright"),
            ("tester", "pytest"),
        ],
        Language::JavaScript => &[
            ("formatter", "prettier"),
            ("linter", "eslint"),
            ("tester", "auto"),
        ],
        Language::TypeScript => &[
            ("formatter", "prettier"),
            ("linter", "eslint"),
            ("typechecker", "tsc"),
            ("tester", "auto"),
        ],
        Language::Rust => &[
            ("formatter", "rustfmt"),
            ("linter", "clippy"),
            ("typechecker", "cargo-check"),
            ("tester", "cargo"),
        ],
    };
    ToolSelection(
        entries
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
    )
}

fn build_config(detected: &[Language]) -> Config {
    // An empty or freshly-created repository has no language evidence yet.
    // Enable auto-detection with all supported languages and tools so the first
    // files added by any contributor are discovered without editing config.
    let (languages, supported, tools) = if detected.is_empty() {
        (
            LanguagesSetting::Auto("auto".to_string()),
            Language::ALL.to_vec(),
            crate::config::schema::ToolsConfig::default(),
        )
    } else {
        let supported: Vec<Language> = Language::ALL
            .iter()
            .copied()
            .filter(|lang| detected.contains(lang))
            .collect();
        (
            LanguagesSetting::Explicit(supported.clone()),
            supported,
            crate::config::schema::ToolsConfig {
                python: ToolSelection::default(),
                javascript: ToolSelection::default(),
                typescript: ToolSelection::default(),
                rust: ToolSelection::default(),
            },
        )
    };
    Config {
        version: 1,
        project: ProjectConfig {
            name: None,
            languages,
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
        tools,
        agents: Default::default(),
        workflow: Default::default(),
        tasks: Vec::new(),
        exceptions: Vec::new(),
    }
}

pub(crate) fn write_config_yaml(ctx: &InitContext<'_>) -> Result<String> {
    let mut config = build_config(ctx.detected);
    if !ctx.project.name.trim().is_empty() && ctx.project.name != "unknown" {
        config.project.name = Some(ctx.project.name.clone());
    }
    if !ctx.detected.is_empty() {
        for lang in ctx.detected {
            let tools = language_tools(*lang);
            match lang {
                Language::Python => config.tools.python = tools,
                Language::JavaScript => config.tools.javascript = tools,
                Language::TypeScript => config.tools.typescript = tools,
                Language::Rust => config.tools.rust = tools,
            }
        }
    }
    let yaml = serde_yaml::to_string(&config).map_err(|e| RepoctlError::Internal(e.to_string()))?;
    write_file(ctx.root, "docs/config.yaml", &yaml)
}

pub(crate) fn write_policies_yaml(_ctx: &InitContext<'_>) -> Result<String> {
    let mut policies = Policies::default();
    // docs/ownership.yaml is always generated, so ownership enforcement is
    // active for every project, single- or multi-language.
    policies.architecture.enforce_boundaries = true;
    policies.architecture.reject_circular_dependencies = true;
    let yaml =
        serde_yaml::to_string(&policies).map_err(|e| RepoctlError::Internal(e.to_string()))?;
    write_file(_ctx.root, "docs/policies.yaml", &yaml)
}

pub(crate) fn write_baseline_json(root: &Path, findings: Option<&[Finding]>) -> Result<String> {
    let baseline = match findings {
        Some(findings) => baseline::refresh(root, findings)?,
        None => crate::model::Baseline {
            version: 1,
            generated_by: "repoctl".to_string(),
            entries: Vec::new(),
        },
    };
    let json = serde_json::to_string_pretty(&baseline)
        .map_err(|e| RepoctlError::Internal(e.to_string()))?;
    write_file(root, ".repoctl/baseline.json", &format!("{json}\n"))
}

pub(crate) fn write_ownership_yaml(ctx: &InitContext<'_>) -> Result<String> {
    let mut globs = vec![".github/**".to_string(), "docs/**".to_string()];
    globs.extend(source_roots(ctx.root));
    globs.extend(super::common::language_globs(ctx.detected));
    globs.dedup();
    let mut content = String::from("version: 1\nowners:\n");
    for glob in globs {
        content.push_str(&format!(
            "  - path: \"{glob}\"\n    owner: \"@{}\"\n",
            ctx.owner
        ));
    }
    write_file(ctx.root, "docs/ownership.yaml", &content)
}

/// Generate a normative `docs/invariants.md` whose executable bullets match
/// `policy::invariants::parse_invariants` and whose prose is project-neutral.
pub(crate) fn write_invariants_md(ctx: &InitContext<'_>) -> Result<String> {
    let mut lines = vec![
        "# Architecture invariants and review bar".to_string(),
        String::new(),
        "Status: normative".to_string(),
        String::new(),
        "Executable bullets are enforced by `repoctl` during `check`, `verify`, and".to_string(),
        "`commit-gate`. Ownership lives in `docs/ownership.yaml`; tool selection and".to_string(),
        "thresholds live in `docs/config.yaml` and `docs/policies.yaml`.".to_string(),
        String::new(),
        "## Executable invariants".to_string(),
        String::new(),
    ];

    let detected: Vec<Language> = if ctx.detected.is_empty() {
        Language::ALL.to_vec()
    } else {
        ctx.detected.to_vec()
    };
    let mut patterns: Vec<&'static str> = detected
        .iter()
        .flat_map(|lang| match *lang {
            Language::Rust => &["Command::new(\"sh\")", "Command::new(\"bash\")"][..],
            Language::Python => &["os.system(", "subprocess.call(\"sh\""][..],
            Language::JavaScript | Language::TypeScript => {
                &["child_process.exec(", "child_process.execSync("][..]
            }
        })
        .copied()
        .collect();
    if patterns.is_empty() {
        patterns.push("eval(");
    }
    let mut globs = coverage_globs(ctx.root, ctx.detected);
    if globs.is_empty() {
        globs.push("src/**".to_string());
    }
    for glob in globs.into_iter().take(2) {
        for forbidden in &patterns {
            lines.push(format!("- forbid `{}` in \"{}\"", forbidden, glob));
        }
    }
    for manifest in [
        "Cargo.toml",
        "pyproject.toml",
        "package.json",
        "tsconfig.json",
    ] {
        if ctx.root.join(manifest).is_file() {
            lines.push(format!("- require \"{manifest}\""));
        }
    }

    lines.extend([
        String::new(),
        "## PR review checklist".to_string(),
        String::new(),
        "Judge design first. Mechanical formatting, lint, and complexity checks are".to_string(),
        "enforced by the configured tools and limits in `docs/policies.yaml`.".to_string(),
        String::new(),
        "1. Keep changes inside the declared ownership roots in `docs/ownership.yaml`.".to_string(),
        "2. Add or update tests for behavior changes.".to_string(),
        "3. Do not weaken policies or edit baseline files to make checks pass; use".to_string(),
        "   `repoctl kaizen --refresh` to establish a reviewable baseline.".to_string(),
        "4. Do not add silent bypasses, hidden flags, or shell-interpolated commands.".to_string(),
        "5. Describe what changed, why, and the verification commands you ran.".to_string(),
        String::new(),
    ]);
    write_file(ctx.root, "docs/invariants.md", &lines.join("\n"))
}

fn issue_workflow_lines() -> &'static [&'static str] {
    &[
        "## GitHub issues",
        "1. Search existing issues; link if one matches.",
        "2. If none: title = conventional-commit summary; body = what/why/how tested/linked issue(s).",
        "3. Tags: related issue numbers, or leave empty if none. Publish the issue.",
        "",
    ]
}

fn baseline_note_lines() -> &'static [&'static str] {
    &[
        "Never mutate `docs/policies.yaml`, `docs/config.yaml`, or `.repoctl/baseline.json` directly; use `repoctl kaizen --refresh`",
        "to rebuild the baseline. Never silently skip missing required tools.",
        "",
    ]
}

pub(crate) fn write_agents_md(ctx: &InitContext<'_>) -> Result<String> {
    let mut lines = vec![
        "# Agent Instructions".to_string(),
        String::new(),
        format!("Project: {}", ctx.name),
        String::new(),
        "## Before changing code".to_string(),
        "1. Run `repoctl agent` and read this file plus `docs/ownership.yaml` and".to_string(),
        "   `docs/invariants.md`.".to_string(),
        "2. Identify affected modules and propose a concise plan.".to_string(),
        String::new(),
        "## During implementation".to_string(),
        "- Modify the canonical owner; avoid duplicate implementations.".to_string(),
        "- Add/update tests in `tests/` for behavior changes.".to_string(),
        "- Do not weaken policies or edit baseline files to make checks pass.".to_string(),
        "- Never silently skip missing required tools; report skipped checks honestly.".to_string(),
        String::new(),
        "## Before completion".to_string(),
        "1. Run focused tests (`repoctl test --all` or your repo's test command).".to_string(),
        "2. Run `repoctl check` and `repoctl commit-gate -m \"feat(scope): subject\"`.".to_string(),
        "3. Inspect the complete Git diff.".to_string(),
        "4. Report changed files, checks/results, skipped checks, and remaining risks.".to_string(),
        String::new(),
        "For broad or release-impacting changes, run `repoctl verify`.".to_string(),
        String::new(),
        "## Commit message format".to_string(),
        "Use conventional commits (`type(scope): subject`), max 72 characters, imperative mood, no trailing period.".to_string(),
        String::new(),
        "## Pull request format".to_string(),
        "Title: `type(scope): subject`. Body: what changed, why, how it was tested, and any linked issue.".to_string(),
        String::new(),
        "## Pull request checklist".to_string(),
        "- [ ] Commit messages follow `type(scope): subject`".to_string(),
        "- [ ] Test suite passes and `repoctl check` / `repoctl commit-gate` pass".to_string(),
        "- [ ] Policies / baseline were not weakened to make checks pass".to_string(),
        "- [ ] Tests were added or updated for the behavior change".to_string(),
        "- [ ] Complete Git diff was inspected".to_string(),
        String::new(),
    ];
    lines.extend(issue_workflow_lines().iter().map(|s| (*s).to_string()));
    lines.extend(baseline_note_lines().iter().map(|s| (*s).to_string()));
    write_file(ctx.root, "AGENTS.md", &lines.join("\n"))
}

pub(crate) fn write_agents_skill_md(ctx: &InitContext<'_>) -> Result<String> {
    let mut lines = vec![
        "# repoctl Skill".to_string(),
        String::new(),
        format!("Project: {}", ctx.name),
        String::new(),
        "## Commands".to_string(),
        "- `repoctl init [--force|--owner <handle>|--seed-baseline]` — scaffold repoctl management"
            .to_string(),
        "- `repoctl detect` — report languages, manifests, workspaces".to_string(),
        "- `repoctl inspect` — summarize structure and active policy".to_string(),
        "- `repoctl doctor` — check required tools".to_string(),
        "- `repoctl check` — format/lint/typecheck + config validation".to_string(),
        "- `repoctl test [--changed|--all]` — run tests".to_string(),
        "- `repoctl build` — build detected targets".to_string(),
        "- `repoctl verify` — full verification gate".to_string(),
        "- `repoctl commit-gate -m <msg> [--commit]` — validate pending changes; `--commit` creates the commit only when every check passes".to_string(),
        "- `repoctl kaizen [--refresh|--prune-fixed|--explain <fp>]` — quality/hygiene ratchet".to_string(),
        "- `repoctl agent [--validate|--report]` — agent context packet".to_string(),
        "- `repoctl hooks install|status|uninstall` — optional local Git hooks (not required; `commit-gate` and CI are authoritative)".to_string(),
        "- `repoctl release` — release readiness (no publish)".to_string(),
        String::new(),
        "## Workflow".to_string(),
        "1. `repoctl init` once to scaffold".to_string(),
        "2. `repoctl doctor` to confirm required tools".to_string(),
        "3. `repoctl check` then `repoctl test` on every change".to_string(),
        "4. `repoctl commit-gate -m \"feat(scope): subject\"` before commit".to_string(),
        "5. `repoctl verify` before release".to_string(),
        String::new(),
    ];
    lines.extend(issue_workflow_lines().iter().map(|s| (*s).to_string()));
    lines.extend(baseline_note_lines().iter().map(|s| (*s).to_string()));
    write_file(ctx.root, ".agents/Skill.md", &lines.join("\n"))
}

pub(crate) fn write_issue_config_yml(root: &Path) -> Result<String> {
    write_file(
        root,
        ".github/ISSUE_TEMPLATE/config.yml",
        "blank_issues_enabled: false\n",
    )
}

pub(crate) fn write_issue_bug_report_md(ctx: &InitContext<'_>) -> Result<String> {
    let content = format!(
        "---\nname: Bug report\nabout: Report a problem in {}\ntitle: '[BUG] '\nlabels: ['bug']\n---\n\n## What happened\n\n## What you expected to happen\n\n## How to reproduce\n\n## Environment\n- OS:\n- {} version:\n",
        ctx.name, ctx.name
    );
    write_file(ctx.root, ".github/ISSUE_TEMPLATE/bug_report.md", &content)
}

pub(crate) fn write_issue_feature_request_md(ctx: &InitContext<'_>) -> Result<String> {
    let content = format!(
        "---\nname: Feature request\nabout: Suggest an idea for {}\ntitle: '[FEATURE] '\nlabels: ['enhancement']\n---\n\n## Is your feature request related to a problem? Please describe.\n\n## Describe the solution you'd like\n\n## Describe alternatives you've considered\n",
        ctx.name
    );
    write_file(
        ctx.root,
        ".github/ISSUE_TEMPLATE/feature_request.md",
        &content,
    )
}

pub(crate) fn write_codeowners(ctx: &InitContext<'_>) -> Result<String> {
    let mut lines: Vec<String> = Vec::new();
    if ctx.owner == "userNameofGithubAccount" {
        lines.push("# Replace @userNameofGithubAccount with your GitHub handle, or run".into());
        lines.push("# `repoctl init --force --owner <handle>`.".into());
    }
    lines.push(format!("/.github/ @{}", ctx.owner));
    lines.push(format!("/docs/ @{}", ctx.owner));
    for dir in source_roots(ctx.root) {
        lines.push(format!("/{}/ @{}", dir.trim_end_matches("/**"), ctx.owner));
    }
    for glob in super::common::language_globs(ctx.detected) {
        lines.push(format!("/{} @{}", glob, ctx.owner));
    }
    lines.dedup();
    lines.push(String::new());
    write_file(ctx.root, ".github/CODEOWNERS", &lines.join("\n"))
}

pub(crate) fn write_pull_request_template_md(ctx: &InitContext<'_>) -> Result<String> {
    let content = format!(
        "## What and why\n\n<!-- What changed in {}, and the problem it solves. -->\n\nCloses #\n\n## Verification\n\n<!-- Exact commands you ran and their result. -->\n\n```sh\nrepoctl check\nrepoctl test --all\nrepoctl verify\n```\n\n## Checklist\n\n- [ ] Focused regression test added (for bug fixes).\n- [ ] `repoctl check`, `repoctl test`, and `repoctl commit-gate` pass on the code I touched.\n- [ ] No local paths, machine names, secrets or generated files in the diff.\n",
        ctx.name
    );
    write_file(ctx.root, ".github/PULL_REQUEST_TEMPLATE.md", &content)
}

pub(crate) fn write_security_md(ctx: &InitContext<'_>) -> Result<String> {
    let versions = detected_versions(ctx.root);
    let mut table =
        String::from("| Version | Supported          |\n|---------|--------------------|\n");
    if versions.is_empty() {
        table.push_str("| current | :white_check_mark: |\n");
    } else {
        let mut series_list: Vec<String> = versions
            .iter()
            .map(|(_, version)| {
                format!(
                    "{}.x",
                    version.split('.').take(2).collect::<Vec<_>>().join(".")
                )
            })
            .collect();
        series_list.sort();
        series_list.dedup();
        for series in series_list {
            table.push_str(&format!("| {series} | :white_check_mark: |\n"));
        }
    }
    let content = format!(
        "# Security Policy\n\n## Supported Versions\n\n{}\n## Reporting a Vulnerability\n\nPlease open a security issue describing the vulnerability. Do not disclose publicly until the issue has been triaged.\n",
        table
    );
    write_file(ctx.root, ".github/SECURITY.md", &content)
}

pub(crate) fn write_gitignore(ctx: &InitContext<'_>) -> Result<String> {
    let mut patterns: Vec<String> = vec![".repoctl/".to_string()];
    patterns.extend(default_excludes().into_iter().filter(|p| p != ".git"));
    patterns.extend(default_prohibited_files());
    patterns.extend([
        ".DS_Store".to_string(),
        "*.log".to_string(),
        "!/.env.example".to_string(),
        "!/.env.sample".to_string(),
        "!/.env.template".to_string(),
    ]);
    for lang in ctx.detected {
        match lang {
            Language::Python => patterns.extend(
                ["*.py[cod]", "*.egg-info/", ".coverage", "htmlcov/"]
                    .into_iter()
                    .map(str::to_string),
            ),
            Language::Rust => patterns.extend(["**/*.rs.bk"].into_iter().map(str::to_string)),
            Language::JavaScript | Language::TypeScript => {
                patterns.extend(["*.tsbuildinfo"].into_iter().map(str::to_string))
            }
        }
    }
    patterns.sort();
    patterns.dedup();

    let path = ctx.root.join(".gitignore");
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let present: Vec<&str> = existing
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let missing: Vec<&str> = patterns
        .iter()
        .map(String::as_str)
        .filter(|p| !present.contains(p) && !present.contains(&p.trim_end_matches('/')))
        .collect();
    if !missing.is_empty() {
        let mut content = existing;
        if !content.is_empty() && !content.ends_with('\n') {
            content.push('\n');
        }
        if !content.is_empty() && !content.ends_with("\n\n") {
            content.push('\n');
        }
        content.push_str(&missing.join("\n"));
        content.push('\n');
        std::fs::write(&path, content)?;
    }
    Ok(".gitignore".to_string())
}

pub(crate) fn write_changelog_md(ctx: &InitContext<'_>) -> Result<String> {
    let version = detected_versions(ctx.root)
        .into_iter()
        .next()
        .map(|(_, v)| v)
        .unwrap_or_else(|| "Unreleased".to_string());
    let content = format!(
        "# Changelog\n\nAll notable changes to {} are documented here.\n\n## {version}\n\n- Initial release.\n",
        ctx.name
    );
    write_file(ctx.root, "CHANGELOG.md", &content)
}

const INSTALL_REPOCTL: &str = r#"      - name: Install repoctl
        shell: bash
        env:
          GH_TOKEN: ${{ github.token }}
        run: |
          if command -v repoctl >/dev/null 2>&1; then
            echo "repoctl already on PATH"
            exit 0
          fi
          if [ -f Cargo.toml ] && grep -q '^name = "repoctl"' Cargo.toml; then
            cargo build --release --bin repoctl
            echo "$(pwd)/target/release" >> "$GITHUB_PATH"
            exit 0
          fi
          case "$(uname -s)-$(uname -m)" in
            Linux-x86_64)  target="x86_64-unknown-linux-gnu" ;;
            Linux-aarch64) target="aarch64-unknown-linux-gnu" ;;
            Darwin-x86_64) target="x86_64-apple-darwin" ;;
            Darwin-arm64)  target="aarch64-apple-darwin" ;;
            *) echo "Unsupported platform: $(uname -s)-$(uname -m)" >&2; exit 1 ;;
          esac
          if gh release download --repo magichrist/repoctl \
              --pattern "repoctl-*-${target}.tar.gz" \
              --pattern "repoctl-*-${target}.tar.gz.sha256"; then
            archive=$(ls repoctl-*-"${target}".tar.gz | head -n 1)
            if command -v sha256sum >/dev/null 2>&1; then
              sha256sum --check "${archive}.sha256"
            else
              shasum -a 256 --check "${archive}.sha256"
            fi
            mkdir -p "$RUNNER_TEMP/repoctl-bin"
            tar -xzf "$archive" -C "$RUNNER_TEMP/repoctl-bin"
            echo "$RUNNER_TEMP/repoctl-bin" >> "$GITHUB_PATH"
          else
            echo "No release binary for ${target}; falling back to building repoctl from source"
            cargo install --git https://github.com/magichrist/repoctl.git --locked
          fi
"#;

pub(crate) fn write_ci_yml(root: &Path) -> Result<String> {
    let template = r#"# Generated by repoctl init
name: CI

on:
  push:
    branches: [ main, dev ]
  pull_request:

jobs:
  quality:
    name: Quality gates
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
@@INSTALL_REPOCTL@@      - name: Check
        run: repoctl check
      - name: Test
        run: repoctl test --all
      - name: Verify
        run: repoctl verify

  cross-platform:
    name: Build and check (${{ matrix.os }})
    strategy:
      fail-fast: false
      matrix:
        os: [ubuntu-latest, macos-latest]
    runs-on: ${{ matrix.os }}
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
@@INSTALL_REPOCTL@@      - name: Check
        run: repoctl check
      - name: Test
        run: repoctl test --all
"#;
    let content = template.replace("@@INSTALL_REPOCTL@@", INSTALL_REPOCTL);
    write_file(root, ".github/workflows/ci.yml", &content)
}

pub(crate) fn write_ratchet_diff_yml(root: &Path) -> Result<String> {
    let template = r#"name: Ratchet diff

on:
  push:
    branches: [ main, dev ]
  pull_request:
    types: [opened, synchronize, reopened, ready_for_review]
  merge_group:
  workflow_dispatch:

permissions:
  contents: read

concurrency:
  group: ratchet-diff-${{ github.workflow }}-${{ github.event_name }}-${{ github.ref }}
  cancel-in-progress: ${{ github.event_name == 'pull_request' }}

jobs:
  ratchet-diff:
    name: Ratchet diff
    runs-on: ubuntu-latest
    timeout-minutes: 30
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
@@INSTALL_REPOCTL@@      - name: Run repoctl verify
        id: verify
        run: |
          report="$RUNNER_TEMP/ratchet-diff.json"
          rc=0
          repoctl verify --format json > "$report" 2>&1 || rc=$?
          echo "has_report=true" >> "$GITHUB_OUTPUT"
          cat "$report"
          exit "$rc"

      - name: Upload ratchet-diff JSON report
        if: always() && steps.verify.outputs.has_report == 'true'
        uses: actions/upload-artifact@v4
        with:
          name: ratchet-diff
          path: ${{ runner.temp }}/ratchet-diff.json
          retention-days: 14
          if-no-files-found: ignore
"#;
    let content = template.replace("@@INSTALL_REPOCTL@@", INSTALL_REPOCTL);
    write_file(root, ".github/workflows/ratchet-diff.yml", &content)
}
