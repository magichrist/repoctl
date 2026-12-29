//! Informational and agent-facing commands: `inspect`, `doctor`, `kaizen`,
//! `agent`.

use serde::Serialize;

use crate::agent::{context as agent_context, report as agent_report};
use crate::commands::{emit, emit_error, finish_run, run_exit_code, show_run, Context};
use crate::config::load;
use crate::error::{Result, EXIT_OK, EXIT_POLICY, EXIT_TOOL_MISSING};
use crate::kaizen::{baseline, ratchet, registry};
use crate::model::{findings_to_diagnostics, Baseline, OutputFormat, TaskKind, ToolStatus};
use crate::policy::{is_expired, path_matches_glob};

#[derive(Debug, Serialize)]
pub struct InspectReport<'a> {
    pub project: &'a crate::model::Project,
    pub config_paths: Vec<String>,
    pub policies: &'a crate::config::schema::Policies,
    pub workflow_tasks: Vec<String>,
    pub baseline_entries: usize,
    pub tools: Vec<ToolStatus>,
}

pub fn inspect(ctx: &Context, format: OutputFormat, quiet: bool, _no_color: bool) -> Result<i32> {
    let config_paths = load::config_paths(&ctx.root);
    let baseline = load::load_baseline(&ctx.root)?;
    let tools = ctx.tool_statuses();
    let workflow_tasks = ctx
        .workflow
        .as_ref()
        .map(|w| {
            let mut names: Vec<String> = w.workflows.keys().cloned().collect();
            names.sort();
            names
        })
        .unwrap_or_default();

    match format {
        OutputFormat::Json | OutputFormat::Sarif => {
            let report = InspectReport {
                project: &ctx.project,
                config_paths,
                policies: &ctx.policies,
                workflow_tasks,
                baseline_entries: baseline.entries.len(),
                tools,
            };
            emit(
                serde_json::to_string_pretty(&report)
                    .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?,
                quiet,
            );
        }
        OutputFormat::Human => {
            let mut lines = Vec::new();
            lines.push(format!("Project: {}", ctx.project.name));
            lines.push(format!("Root: {}", ctx.project.root.display()));
            let langs: Vec<String> = ctx
                .project
                .languages
                .iter()
                .map(|l| format!("{} ({:.2})", l.language, l.confidence))
                .collect();
            lines.push(format!(
                "Languages: {}",
                if langs.is_empty() {
                    "none".into()
                } else {
                    langs.join(", ")
                }
            ));
            lines.push(format!(
                "Packages: {} | Workspaces: {} | Files: {} (source {}, tests {}, generated {}, vendored {})",
                ctx.project.packages.len(),
                ctx.project.workspaces.len(),
                ctx.project.counts.total,
                ctx.project.counts.source,
                ctx.project.counts.tests,
                ctx.project.counts.generated,
                ctx.project.counts.vendored
            ));
            lines.push(format!(
                "Config files: {}",
                if config_paths.is_empty() {
                    "none".into()
                } else {
                    config_paths.join(", ")
                }
            ));
            lines.push(format!(
                "Policy: architecture={} invariants={} kaizen={} ratchet={} conventional_commits={}",
                ctx.policies.architecture.enforce_boundaries,
                ctx.policies.invariants.enforce,
                ctx.policies.kaizen.enabled,
                ctx.policies.kaizen.ratchet,
                ctx.policies.git.conventional_commits
            ));
            lines.push(format!("Baseline entries: {}", baseline.entries.len()));
            if !workflow_tasks.is_empty() {
                lines.push(format!("Custom workflows: {}", workflow_tasks.join(", ")));
            }
            let missing: Vec<&ToolStatus> = tools
                .iter()
                .filter(|t| !t.available && t.required)
                .collect();
            lines.push(format!(
                "Required tools: {} available, {} missing",
                tools.iter().filter(|t| t.available && t.required).count(),
                missing.len()
            ));
            for tool in missing {
                lines.push(format!(
                    "  missing: {} ({})",
                    tool.name,
                    tool.install_hint
                        .as_deref()
                        .unwrap_or("install required tool")
                ));
            }
            emit(lines.join("\n"), quiet);
        }
    }
    Ok(EXIT_OK)
}

pub fn doctor(ctx: &Context, format: OutputFormat, quiet: bool, no_color: bool) -> Result<i32> {
    let statuses = ctx.tool_statuses();
    let text = crate::report::render_doctor(&statuses, format)?;
    emit(text, quiet);
    let _ = no_color;
    if statuses.iter().any(|s| s.required && !s.available) {
        emit_error(
            "doctor: required tools are missing; install them or adjust docs/config.yaml (never silently skipped)."
                .to_string(),
        );
        Ok(EXIT_TOOL_MISSING)
    } else {
        Ok(EXIT_OK)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn kaizen(
    ctx: &Context,
    refresh: bool,
    prune_fixed: bool,
    explain: Option<&str>,
    strict: bool,
    changed_only: bool,
    format: OutputFormat,
    verbose: bool,
    quiet: bool,
    no_color: bool,
) -> Result<i32> {
    let changed: Option<Vec<String>> = if changed_only {
        Some(ctx.git_report(None)?.all_changed_paths())
    } else {
        None
    };

    if let Some(fingerprint) = explain {
        return explain_fingerprint(ctx, fingerprint, changed.as_deref(), format, quiet);
    }
    if prune_fixed {
        return prune_baseline(ctx, format, verbose, quiet);
    }

    if refresh {
        let findings = ratchet::collect_findings(
            &ctx.root,
            &ctx.project,
            &ctx.config,
            &ctx.policies,
            changed.as_deref(),
        );
        let before = load::load_baseline(&ctx.root)?;
        let updated = baseline::refresh(&ctx.root, &findings)?;
        baseline::save(&ctx.root, &updated)?;
        let diff = baseline::diff(&before, &findings);
        if format == OutputFormat::Json {
            #[derive(Serialize)]
            struct RefreshReport {
                baseline_entries: usize,
                new: usize,
                fixed: usize,
                retained: usize,
            }
            emit(
                serde_json::to_string_pretty(&RefreshReport {
                    baseline_entries: updated.entries.len(),
                    new: diff.new.len(),
                    fixed: diff.fixed.len(),
                    retained: diff.retained,
                })
                .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?,
                quiet,
            );
        } else {
            emit(
                format!(
                    "Baseline refreshed: {} entries (new {}, fixed {}, retained {})",
                    updated.entries.len(),
                    diff.new.len(),
                    diff.fixed.len(),
                    diff.retained
                ),
                quiet,
            );
            if verbose {
                for f in &diff.new {
                    emit(format!("  + {} {}", f.path, f.message), quiet);
                }
                for f in &diff.fixed {
                    emit(format!("  - {} {}", f.path, f.message), quiet);
                }
            }
        }
        return Ok(EXIT_OK);
    }

    let report = if strict {
        let mut exceptions = ctx.config.exceptions.clone();
        exceptions.extend(ctx.policies.exceptions.clone());
        let findings = ratchet::collect_findings(
            &ctx.root,
            &ctx.project,
            &ctx.config,
            &ctx.policies,
            changed.as_deref(),
        );
        ratchet::apply(findings, &Baseline::default(), &ctx.policies, &exceptions)
    } else {
        ratchet::evaluate(
            &ctx.root,
            &ctx.project,
            &ctx.config,
            &ctx.policies,
            changed.as_deref(),
        )?
    };

    let text = crate::report::render_kaizen(&report, format, verbose, no_color)?;
    emit(text, quiet);
    if report.passed {
        Ok(EXIT_OK)
    } else {
        Ok(EXIT_POLICY)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn agent(
    ctx: &Context,
    validate: bool,
    report_only: bool,
    format: OutputFormat,
    verbose: bool,
    quiet: bool,
    no_color: bool,
) -> Result<i32> {
    let git = ctx.git_report(None).unwrap_or_default();
    let statuses = ctx.tool_statuses();
    let packet = agent_context::build(
        &ctx.root,
        &ctx.project,
        &ctx.config,
        &ctx.policies,
        &statuses,
        &git,
    );

    if !validate && !report_only {
        let text = crate::report::render_agent(&packet, format)?;
        emit(text, quiet);
        return Ok(EXIT_OK);
    }

    let all_tasks = crate::adapters::tasks(&ctx.project, &ctx.config);
    let check_kinds = [
        TaskKind::FormatCheck,
        TaskKind::Lint,
        TaskKind::Typecheck,
        TaskKind::ConfigValidate,
    ];
    let tasks = crate::execution::task::filter_tasks(&all_tasks, &check_kinds);
    let results = crate::execution::runner::run_tasks(&ctx.root, &tasks, ctx.max_parallel())?;
    let config_diags = load::validate_config(&ctx.root);
    let mut run = finish_run("agent --validate", ctx, results, config_diags.clone());
    if config_diags
        .iter()
        .any(|d| d.class == crate::error::ErrorClass::Configuration)
    {
        run.status = crate::model::RunStatus::Failed;
    }

    let kreport = ratchet::evaluate(&ctx.root, &ctx.project, &ctx.config, &ctx.policies, None)?;
    let policy_files: Vec<String> = git
        .all_changed_paths()
        .into_iter()
        .filter(|p| {
            p == "docs/policies.yaml"
                || p == "docs/config.yaml"
                || p == ".repoctl/policies.yaml"
                || p == ".repoctl/baseline.json"
                || p == ".repoctl/config.yaml"
        })
        .collect();
    let validation = agent_report::validate(&ctx.root, &run, &kreport, &policy_files);

    if report_only {
        match format {
            OutputFormat::Json | OutputFormat::Sarif => emit(
                serde_json::to_string_pretty(&validation)
                    .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?,
                quiet,
            ),
            OutputFormat::Human => {
                let mut lines = vec![format!(
                    "Agent validation: {}",
                    if validation.valid { "PASS" } else { "FAIL" }
                )];
                for check in &validation.checks {
                    lines.push(format!(
                        "  [{}] {}: {}",
                        if check.passed { "PASS" } else { "FAIL" },
                        check.name,
                        check.detail
                    ));
                }
                for skipped in &validation.skipped {
                    lines.push(format!("  [SKIP] {skipped}"));
                }
                emit(lines.join("\n"), quiet);
            }
        }
    } else if validate {
        show_run(&run, format, verbose, quiet, no_color)?;
        let kaizen_text = crate::report::render_kaizen(&kreport, format, verbose, no_color)?;
        emit(kaizen_text, quiet);
        emit(
            format!(
                "Agent policy/baseline protection: {}",
                if validation.valid { "PASS" } else { "FAIL" }
            ),
            quiet,
        );
        for check in &validation.checks {
            if !check.passed {
                emit_error(format!("  [FAIL] {}: {}", check.name, check.detail));
            }
        }
        if !validation.valid || run_exit_code(&run) != EXIT_OK || !kreport.passed {
            return Ok(crate::error::EXIT_POLICY);
        }
    }
    Ok(EXIT_OK)
}

/// Diagnostics helper used when policy checks must be surfaced as task failures.
pub fn findings_as_diagnostics(
    report: &crate::model::KaizenReport,
) -> Vec<crate::error::Diagnostic> {
    findings_to_diagnostics(&report.findings, !report.passed)
}

fn prune_baseline(ctx: &Context, format: OutputFormat, verbose: bool, quiet: bool) -> Result<i32> {
    let before = load::load_baseline(&ctx.root)?;
    let findings =
        ratchet::collect_findings(&ctx.root, &ctx.project, &ctx.config, &ctx.policies, None);
    let removed = baseline::prune_fixed(&ctx.root, &findings)?;
    let retained = before.entries.len() - removed.len();
    match format {
        OutputFormat::Json => {
            #[derive(Serialize)]
            struct PruneReport {
                before: usize,
                retained: usize,
                removed: usize,
                removed_entries: Vec<String>,
            }
            emit(
                serde_json::to_string_pretty(&PruneReport {
                    before: before.entries.len(),
                    retained,
                    removed: removed.len(),
                    removed_entries: removed
                        .iter()
                        .map(|e| format!("{}: {}", e.path, e.message))
                        .collect(),
                })
                .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?,
                quiet,
            );
        }
        _ => {
            emit(
                format!(
                    "Baseline pruned: {} entries (removed {}, retained {})",
                    before.entries.len(),
                    removed.len(),
                    retained
                ),
                quiet,
            );
            if verbose {
                for entry in &removed {
                    emit(format!("  - {} {}", entry.path, entry.message), quiet);
                }
            }
        }
    }
    Ok(EXIT_OK)
}

fn explain_fingerprint(
    ctx: &Context,
    fingerprint: &str,
    changed: Option<&[String]>,
    format: OutputFormat,
    quiet: bool,
) -> Result<i32> {
    let stored = load::load_baseline(&ctx.root)?;
    let findings =
        ratchet::collect_findings(&ctx.root, &ctx.project, &ctx.config, &ctx.policies, changed);
    let matching = findings.iter().find(|f| {
        let (stable, legacy) = f.fingerprint_keys();
        stable == fingerprint
            || legacy == fingerprint
            || stored.entries.iter().any(|e| {
                e.fingerprint == fingerprint && crate::model::finding_matches_baseline_entry(f, e)
            })
    });
    let baseline_entry = stored.entries.iter().find(|e| e.fingerprint == fingerprint);
    let exceptions: Vec<_> = ctx
        .config
        .exceptions
        .iter()
        .chain(ctx.policies.exceptions.iter())
        .collect();
    let exception = matching.and_then(|f| {
        exceptions.iter().copied().find(|exc| {
            (exc.rule_id == "*" || exc.rule_id == f.rule_id)
                && path_matches_glob(&exc.path, &f.path)
        })
    });

    let rule = matching
        .and_then(|f| registry::rule(&f.rule_id))
        .or_else(|| baseline_entry.and_then(|e| registry::rule(&e.rule_id)));
    let state = if matching.is_some() {
        "active"
    } else if baseline_entry.is_some() {
        "fixed"
    } else {
        "unknown"
    };
    match format {
        OutputFormat::Json => {
            #[derive(Serialize)]
            struct ExplainReport<'a> {
                fingerprint: &'a str,
                state: &'a str,
                rule_id: Option<String>,
                path: Option<String>,
                message: Option<String>,
                baseline_status: Option<String>,
                first_seen: Option<String>,
                exception: Option<String>,
                exception_expired: bool,
                rationale: Option<String>,
                remediation: Option<String>,
            }
            emit(
                serde_json::to_string_pretty(&ExplainReport {
                    fingerprint,
                    state,
                    rule_id: rule.map(|r| r.id.to_string()),
                    path: matching
                        .map(|f| f.path.clone())
                        .or_else(|| baseline_entry.map(|e| e.path.clone())),
                    message: matching
                        .map(|f| f.message.clone())
                        .or_else(|| baseline_entry.map(|e| e.message.clone())),
                    baseline_status: matching.map(|f| f.baseline_status.as_str().to_string()),
                    first_seen: baseline_entry.map(|e| e.first_seen.clone()),
                    exception: exception.map(|e| format!("{} (owner: {})", e.reason, e.owner)),
                    exception_expired: exception
                        .map(|e| is_expired(e.expires.as_deref()))
                        .unwrap_or(false),
                    rationale: rule.map(|r| r.explanation.to_string()),
                    remediation: rule.map(|r| r.remediation.to_string()),
                })
                .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))?,
                quiet,
            );
        }
        _ => {
            let mut lines = vec![format!("Fingerprint: {fingerprint} ({state})")];
            if let Some(f) = matching {
                lines.push(format!("  rule: {} | path: {}", f.rule_id, f.path));
                lines.push(format!("  message: {}", f.message));
                lines.push(format!("  baseline status: {}", f.baseline_status.as_str()));
                lines.push(format!("  canonical key: {}", f.fingerprint));
                lines.push(format!("  legacy key: {}", f.legacy_fingerprint()));
            }
            if let Some(entry) = baseline_entry {
                lines.push(format!("  baseline first seen: {}", entry.first_seen));
                if matching.is_none() {
                    lines.push(format!("  rule: {} | path: {}", entry.rule_id, entry.path));
                    lines.push(format!("  baseline message: {}", entry.message));
                }
            }
            if let Some(rule) = rule {
                lines.push(format!("  rationale: {}", rule.explanation));
                lines.push(format!("  remediation: {}", rule.remediation));
            }
            if let Some(exc) = exception {
                lines.push(format!(
                    "  exception: {} (owner: {}{})",
                    exc.reason,
                    exc.owner,
                    exc.expires
                        .as_deref()
                        .map(|d| format!(", expires: {d}"))
                        .unwrap_or_default()
                ));
                if is_expired(exc.expires.as_deref()) {
                    lines.push("  exception is expired and no longer applied".to_string());
                }
            }
            emit(lines.join("\n"), quiet);
        }
    }
    Ok(EXIT_OK)
}
