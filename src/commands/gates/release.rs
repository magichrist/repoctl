//! `repoctl release` — release readiness checks (never publishes or pushes).

use crate::commands::gates::shared::run_task_list;
use crate::commands::gates::verify::build_verify_report;
use crate::commands::{emit, finish_run, show_run, synthetic_result, Context};
use crate::error::{Diagnostic, Result};
use crate::model::{OutputFormat, RunStatus, TaskKind};

pub fn release(
    ctx: &Context,
    skip_verify: bool,
    format: OutputFormat,
    verbose: bool,
    quiet: bool,
    no_color: bool,
) -> Result<i32> {
    let mut diagnostics = Vec::new();
    let mut results = Vec::new();

    if !skip_verify {
        let verify_report = build_verify_report(ctx)?;
        if verify_report.status == RunStatus::Failed {
            diagnostics.extend(verify_report.diagnostics.clone());
            results.extend(verify_report.tasks.clone());
        } else {
            results.push(synthetic_result(
                "verify",
                "full verification",
                TaskKind::Custom("verify".into()),
                true,
                "all configured verification gates passed".into(),
                Vec::new(),
            ));
        }
    } else {
        diagnostics.push(Diagnostic::config(
            "REL002",
            "full verification skipped (--skip-verify); release checks are not authoritative",
        ));
    }

    // Clean-tree check.
    let git_report = ctx.git_report(None).unwrap_or_default();
    let clean = crate::git::is_git_repo(&ctx.root) && git_report.clean_tree;
    results.push(synthetic_result(
        "release-clean-tree",
        "clean working tree",
        TaskKind::Custom("clean-tree".into()),
        clean,
        if clean {
            "working tree clean".into()
        } else {
            "working tree has staged, unstaged, or untracked changes".into()
        },
        if clean {
            Vec::new()
        } else {
            vec![Diagnostic::policy(
                "REL001",
                "working tree must be clean for release",
            )]
        },
    ));

    // Version and changelog consistency.
    let versions = detected_versions(&ctx.root);
    let changelog = ctx.root.join("CHANGELOG.md");
    let changelog_text = std::fs::read_to_string(&changelog).unwrap_or_default();
    let changelog_ok = !changelog_text.trim().is_empty()
        && versions
            .iter()
            .all(|(_, v)| changelog_text.contains(v.as_str()));
    let version_detail = if versions.is_empty() {
        "no Cargo.toml/package.json/pyproject.toml version detected".to_string()
    } else {
        versions
            .iter()
            .map(|(file, v)| format!("{file}={v}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    results.push(synthetic_result(
        "release-version-changelog",
        "version and changelog",
        TaskKind::Custom("version-changelog".into()),
        changelog_ok,
        format!(
            "{version_detail}; CHANGELOG.md {}",
            if changelog_ok {
                "consistent"
            } else {
                "missing or outdated"
            }
        ),
        if changelog_ok {
            Vec::new()
        } else {
            vec![Diagnostic::policy(
                "REL003",
                "CHANGELOG.md must exist and mention every detected package version",
            )]
        },
    ));

    // Package validation (read-only dry-run listings).
    let mut package_tasks = Vec::new();
    if ctx.root.join("Cargo.toml").is_file() {
        package_tasks.push(crate::model::Task::new(
            "release-cargo-package-list",
            TaskKind::Build,
            "cargo package listing",
            vec![
                "cargo".into(),
                "package".into(),
                "--list".into(),
                "--allow-dirty".into(),
            ],
            Some(".".into()),
            crate::model::Requirement::Optional,
            Some(crate::model::Language::Rust),
            None,
        ));
    }
    if ctx.root.join("package.json").is_file() {
        package_tasks.push(crate::model::Task::new(
            "release-npm-pack-dry-run",
            TaskKind::Build,
            "npm package dry-run",
            vec![
                "npm".into(),
                "pack".into(),
                "--dry-run".into(),
                "--json".into(),
            ],
            Some(".".into()),
            crate::model::Requirement::Optional,
            Some(crate::model::Language::JavaScript),
            None,
        ));
    }
    let package_results = run_task_list(ctx, "release", package_tasks)?;
    results.extend(package_results);

    let report = finish_run("release", ctx, results, diagnostics);
    let code = show_run(&report, format, verbose, quiet, no_color)?;
    if format == OutputFormat::Human && !quiet {
        emit("release: no push, tag, or publish performed".into(), true);
    }
    Ok(code)
}

fn detected_versions(root: &std::path::Path) -> Vec<(String, String)> {
    let mut versions = Vec::new();
    let cargo = root.join("Cargo.toml");
    if let Ok(text) = std::fs::read_to_string(cargo) {
        if let Ok(doc) = text.parse::<toml::Value>() {
            if let Some(v) = doc
                .get("package")
                .and_then(|p| p.get("version"))
                .and_then(|v| v.as_str())
            {
                versions.push(("Cargo.toml".into(), v.to_string()));
            }
        }
    }
    let package_json = root.join("package.json");
    if let Ok(text) = std::fs::read_to_string(package_json) {
        if let Ok(doc) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(v) = doc.get("version").and_then(|v| v.as_str()) {
                versions.push(("package.json".into(), v.to_string()));
            }
        }
    }
    let pyproject = root.join("pyproject.toml");
    if let Ok(text) = std::fs::read_to_string(pyproject) {
        if let Ok(doc) = text.parse::<toml::Value>() {
            if let Some(v) = doc
                .get("project")
                .and_then(|p| p.get("version"))
                .and_then(|v| v.as_str())
            {
                versions.push(("pyproject.toml".into(), v.to_string()));
            }
        }
    }
    versions.sort();
    versions
}
