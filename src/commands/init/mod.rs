//! `repoctl init` — initialize a repository for repoctl management.
//!
//! Detects languages and tooling from the current directory tree, then writes
//! `.repoctl/`, `docs/`, `AGENTS.md`, `.agents/Skill.md`, and `.github/`
//! CI/issue/PR/security templates. Existing files are preserved unless
//! `--force` is given. Requires a Git repository.

mod common;
mod templates;

use std::path::Path;

use crate::commands::emit;
use crate::config::load::{load_config, load_policies};
use crate::config::schema::{
    default_excludes, Config, DetectionConfig, LanguagesSetting, PathsConfig,
};
use crate::error::{RepoctlError, Result, EXIT_OK};
use crate::kaizen::ratchet;
use crate::model::{Finding, OutputFormat};
use crate::project;

type FileWriter<'a> = &'a dyn Fn(&templates::InitContext<'_>) -> Result<String>;

/// Generate project-adapted starter files, refusing to overwrite unless `force`.
pub fn init(
    root: &Path,
    force: bool,
    owner: Option<&str>,
    seed_baseline: bool,
    format: OutputFormat,
    quiet: bool,
) -> Result<i32> {
    if !root.join(".git").exists() && !root.join(".git").is_file() {
        return Err(RepoctlError::Configuration(
            "init requires a Git repository (.git not found in target directory). ".to_string()
                + "Run 'git init' first.",
        ));
    }

    let detect_config = Config {
        version: 1,
        project: crate::config::schema::ProjectConfig {
            name: None,
            languages: LanguagesSetting::Auto("auto".to_string()),
        },
        detection: DetectionConfig {
            enabled: true,
            supported: crate::model::Language::ALL.to_vec(),
            monorepo: true,
            classify_generated: true,
        },
        paths: PathsConfig {
            source: crate::config::schema::AutoOrPaths::default(),
            tests: crate::config::schema::AutoOrPaths::default(),
            exclude: default_excludes(),
        },
        tools: Default::default(),
        agents: Default::default(),
        workflow: Default::default(),
        tasks: Vec::new(),
        exceptions: Vec::new(),
    };
    let project = project::detect(root, &detect_config)?;
    let detected = project.detected_languages();
    let owner = common::resolve_owner(root, owner);
    let name = common::project_name(root, &project, &detect_config);
    let ctx = templates::InitContext {
        root,
        project: &project,
        detected: &detected,
        owner: &owner,
        name: &name,
    };

    let write_baseline = |ctx: &templates::InitContext<'_>| -> Result<String> {
        let findings: Option<Vec<Finding>> = if seed_baseline {
            let config = load_config(ctx.root)?;
            let policies = load_policies(ctx.root)?;
            Some(ratchet::collect_findings(
                ctx.root,
                ctx.project,
                &config,
                &policies,
                None,
            ))
        } else {
            None
        };
        templates::write_baseline_json(ctx.root, findings.as_deref())
    };

    let files: Vec<(&str, FileWriter<'_>)> = vec![
        ("docs/config.yaml", &templates::write_config_yaml),
        ("docs/policies.yaml", &templates::write_policies_yaml),
        (".repoctl/baseline.json", &write_baseline),
        ("docs/ownership.yaml", &templates::write_ownership_yaml),
        ("docs/invariants.md", &|ctx| {
            templates::write_invariants_md(ctx)
        }),
        ("AGENTS.md", &templates::write_agents_md),
        (".agents/Skill.md", &templates::write_agents_skill_md),
        (".github/ISSUE_TEMPLATE/config.yml", &|ctx| {
            templates::write_issue_config_yml(ctx.root)
        }),
        (
            ".github/ISSUE_TEMPLATE/bug_report.md",
            &templates::write_issue_bug_report_md,
        ),
        (
            ".github/ISSUE_TEMPLATE/feature_request.md",
            &templates::write_issue_feature_request_md,
        ),
        (".github/CODEOWNERS", &templates::write_codeowners),
        (
            ".github/PULL_REQUEST_TEMPLATE.md",
            &templates::write_pull_request_template_md,
        ),
        (".github/SECURITY.md", &templates::write_security_md),
        (".gitignore", &templates::write_gitignore),
        ("CHANGELOG.md", &templates::write_changelog_md),
        (".github/workflows/ratchet-diff.yml", &|ctx| {
            templates::write_ratchet_diff_yml(ctx.root)
        }),
        (".github/workflows/ci.yml", &|ctx| {
            templates::write_ci_yml(ctx.root)
        }),
    ];

    let conflicts: Vec<String> = files
        .iter()
        .map(|(path, _)| (*path).to_string())
        .filter(|path| *path != ".gitignore" && root.join(path).exists() && !force)
        .collect();
    if !conflicts.is_empty() {
        return Err(RepoctlError::Configuration(format!(
            "init aborted: existing files preserved (use --force to overwrite): {}",
            conflicts.join(", ")
        )));
    }

    let created: Vec<String> = files
        .iter()
        .map(|(_, writer)| writer(&ctx))
        .collect::<Result<_>>()?;

    match format {
        OutputFormat::Json => {
            #[derive(serde::Serialize)]
            struct Report {
                root: String,
                created: Vec<String>,
                conflicts: Vec<String>,
                preserved: Vec<String>,
                detected_languages: Vec<String>,
                detection_mode: &'static str,
            }
            emit(
                serde_json::to_string_pretty(&Report {
                    root: root.to_string_lossy().to_string(),
                    created,
                    conflicts: Vec::new(),
                    preserved: Vec::new(),
                    detected_languages: detected.iter().map(|l| l.as_str().to_string()).collect(),
                    detection_mode: if detected.is_empty() {
                        "auto"
                    } else {
                        "explicit"
                    },
                })
                .map_err(|e| RepoctlError::Internal(e.to_string()))?,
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
            if detected.is_empty() {
                lines.push(
                    "  detected languages: none (auto-detection enabled for all supported languages)"
                        .to_string(),
                );
            } else {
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
