//! `repoctl commit-gate` — validate pending Git changes before commit.

use crate::commands::gates::shared::{
    findings_as_diagnostics, reported_only_diagnostics, run_task_list, select_test_tasks,
};
use crate::commands::{emit, emit_error, finish_run, show_run, synthetic_result, Context};
use crate::error::{
    Diagnostic, RepoctlError, Result, Severity, EXIT_OK, EXIT_POLICY, EXIT_TOOL_EXECUTION,
};
use crate::git;
use crate::kaizen::ratchet;
use crate::model::{
    findings_to_diagnostics, OutputFormat, Requirement, RunReport, RunStatus, Task, TaskKind,
    TaskStatus,
};

#[allow(clippy::too_many_arguments)]
pub fn commit_gate(
    ctx: &Context,
    message: Option<&str>,
    allow_new_violations: bool,
    commit: bool,
    format: OutputFormat,
    verbose: bool,
    quiet: bool,
    no_color: bool,
) -> Result<i32> {
    if !git::is_git_repo(&ctx.root) {
        return Err(crate::error::RepoctlError::UnsupportedProject(
            "commit-gate requires a Git repository".into(),
        ));
    }
    let git_report = ctx.git_report(message)?;
    let changed = git_report.all_changed_paths();
    let mut results = Vec::new();
    let mut extra_diags = Vec::new();
    let mut skipped = Vec::new();

    // 1. Commit message validation.
    if let Some(msg) = message {
        let errors = crate::policy::git::validate_commit_message(msg, &ctx.policies.git);
        let passed = errors.is_empty();
        let diags: Vec<Diagnostic> = errors
            .iter()
            .map(|e| {
                let mut d = Diagnostic::policy(e.clone());
                d.severity = Severity::High;
                d
            })
            .collect();
        extra_diags.extend(diags.clone());
        results.push(synthetic_result(
            "git-message",
            "commit message",
            TaskKind::GitDiff,
            passed,
            if passed {
                "commit message valid".into()
            } else {
                errors.join("; ")
            },
            diags,
        ));
    } else {
        skipped.push("commit message validation (no --message supplied)".to_string());
    }

    // 2. Secret and prohibited-file scan on changed paths.
    let mut secret_diags = Vec::new();
    for path in &changed {
        if crate::policy::git::is_prohibited_path(path, &ctx.policies.git)
            && ctx.policies.git.reject_secrets
        {
            let mut d = Diagnostic::policy(format!("prohibited file staged or changed: {path}"))
                .with_path(path.clone());
            d.severity = Severity::Critical;
            secret_diags.push(d);
        }
        let full = ctx.root.join(path);
        if full.is_file() {
            let bytes = std::fs::read(&full).unwrap_or_default();
            if bytes.len() <= 2 * 1024 * 1024 && crate::project::scanner::is_binary(&bytes) {
                let mut d = Diagnostic::policy(format!("accidental binary file in change: {path}"))
                    .with_path(path.clone());
                d.severity = Severity::Medium;
                secret_diags.push(d);
            } else if let Ok(content) = String::from_utf8(bytes) {
                let findings = crate::policy::git::scan_content_file(path, &content, &ctx.policies);
                secret_diags.extend(findings_to_diagnostics(&findings, true));
            }
        }
    }
    extra_diags.extend(secret_diags.clone());
    results.push(synthetic_result(
        "git-secret-scan",
        "secret and prohibited-file scan",
        TaskKind::SecretScan,
        secret_diags.is_empty(),
        format!("scanned {} changed path(s)", changed.len()),
        secret_diags,
    ));

    // 3. Changed-file invariants, architecture, and Kaizen ratchet.
    let kreport = ratchet::evaluate(
        &ctx.root,
        &ctx.project,
        &ctx.config,
        &ctx.policies,
        Some(&changed),
    )?;
    results.push(synthetic_result(
        "changed-file-policies",
        "changed-file invariants and architecture",
        TaskKind::ChangedFilePolicies,
        kreport.passed || allow_new_violations,
        format!(
            "new={} baseline={} fixed={}",
            kreport.new_violations, kreport.baseline_count, kreport.fixed_violations
        ),
        if allow_new_violations {
            reported_only_diagnostics(&kreport)
        } else {
            findings_as_diagnostics(&kreport)
        },
    ));
    if !kreport.passed {
        if allow_new_violations {
            results.push(synthetic_result(
                "kaizen-ratchet",
                "Kaizen ratchet (violations allowed but reported)",
                TaskKind::KaizenRatchet,
                true,
                format!(
                    "new={} baseline={} fixed={} (allowed by --allow-new-violations)",
                    kreport.new_violations, kreport.baseline_count, kreport.fixed_violations
                ),
                reported_only_diagnostics(&kreport),
            ));
        } else {
            results.push(crate::commands::kaizen_task(
                "kaizen-ratchet",
                "Kaizen ratchet",
                &kreport,
                true,
            ));
        }
    }

    // 4. Language-aware local CI gates (configured tools for every detected
    // language), plus affected-test fallback for projects without CI tasks.
    let ci_tasks = local_ci_tasks(ctx);
    let (test_tasks, _full, reason) = if ci_tasks
        .iter()
        .any(|t| matches!(t.kind, TaskKind::UnitTests | TaskKind::IntegrationTests))
    {
        (
            Vec::new(),
            true,
            "local CI gates run full test suites".into(),
        )
    } else {
        select_test_tasks(ctx, Some(&changed))
    };
    if test_tasks.is_empty() {
        skipped.push("affected tests (no test tasks configured for detected languages)".into());
    } else {
        let test_results = run_task_list(ctx, "commit-gate", test_tasks)?;
        for r in &test_results {
            if r.status == TaskStatus::Skipped {
                skipped.push(format!("{} (skipped)", r.label));
            }
        }
        results.extend(test_results);
    }
    if format == OutputFormat::Human && verbose && !quiet {
        emit(format!("commit-gate test selection: {reason}"), true);
    }

    // 5. Local CI quality gates so failures are caught before reaching Actions.
    results.extend(run_task_list(ctx, "commit-gate", ci_tasks)?);

    let mut report = finish_run("commit-gate", ctx, results, extra_diags);
    let code = show_run(&report, format, verbose, quiet, no_color)?;
    if !skipped.is_empty() && format == OutputFormat::Human && !quiet {
        emit("Skipped checks:".to_string(), true);
        for item in &skipped {
            emit(format!("  - {item}"), true);
        }
    }
    if code != EXIT_OK {
        report.status = RunStatus::Failed;
    }
    if commit {
        return commit_if_authorized(ctx, &report, code, message);
    }
    Ok(code)
}

/// Explicitly opt-in commit: only invoked by `commit-gate --commit -m "..."`.
///
/// Refuses to create a commit unless every check passed with no failures,
/// cancellations, skipped checks, or blocking diagnostics, and staged changes
/// exist. Uses an argument array (`git commit -m <message>`); never a shell.
fn commit_if_authorized(
    ctx: &Context,
    report: &RunReport,
    code: i32,
    message: Option<&str>,
) -> Result<i32> {
    let all_passed = code == EXIT_OK
        && report.status == RunStatus::Passed
        && report.summary.failed == 0
        && report.summary.skipped == 0
        && report.summary.cancelled == 0
        && !report.diagnostics.iter().any(|d| !d.skipped);
    if !all_passed {
        emit_error(
            "commit-gate --commit: refused; all checks must pass with no skipped, failed, or cancelled tasks".to_string(),
        );
        return Ok(EXIT_POLICY);
    }
    let Some(message) = message.filter(|m| !m.trim().is_empty()) else {
        emit_error("commit-gate --commit: refused; a commit message is required".to_string());
        return Ok(EXIT_POLICY);
    };
    let staged = std::process::Command::new("git")
        .current_dir(&ctx.root)
        .args(["diff", "--cached", "--quiet"])
        .status()?;
    if staged.code() == Some(0) {
        emit_error("commit-gate --commit: refused; no staged changes to commit".to_string());
        return Ok(EXIT_POLICY);
    }
    if staged.code() != Some(1) {
        return Err(RepoctlError::ToolFailure(
            "git diff --cached --quiet failed".into(),
        ));
    }
    let output = std::process::Command::new("git")
        .current_dir(&ctx.root)
        .args(["commit", "-m", message])
        .output()?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        emit_error(format!("commit-gate --commit: git commit failed: {detail}"));
        return Ok(EXIT_TOOL_EXECUTION);
    }
    let head = git::run_git(&ctx.root, &["rev-parse", "--short", "HEAD"])
        .unwrap_or_else(|_| "unknown".to_string());
    emit(
        format!("commit-gate --commit: created commit {}", head.trim()),
        false,
    );
    Ok(EXIT_OK)
}

/// Quality tasks built from the canonical adapters for every detected language
/// and its configured tools: a Python project runs ruff/pytest/pyright, a Rust
/// project runs cargo fmt/clippy/test/build, and JS/TS projects use their own
/// configured toolchains. Never hardcodes a single language's tools.
fn local_ci_tasks(ctx: &Context) -> Vec<Task> {
    let mut tasks: Vec<Task> = crate::adapters::tasks(&ctx.project, &ctx.config)
        .into_iter()
        .filter(|t| {
            matches!(
                t.kind,
                TaskKind::FormatCheck
                    | TaskKind::Lint
                    | TaskKind::Typecheck
                    | TaskKind::UnitTests
                    | TaskKind::IntegrationTests
                    | TaskKind::Build
                    | TaskKind::Custom(_)
            )
        })
        .collect();
    if ctx
        .project
        .languages
        .iter()
        .any(|d| d.language == crate::model::Language::Rust)
    {
        tasks.push(Task::new(
            "rust:.:doc-test",
            TaskKind::UnitTests,
            "Rust doc tests",
            vec!["cargo".into(), "test".into(), "--doc".into()],
            Some(".".into()),
            Requirement::Required,
            Some(crate::model::Language::Rust),
            None,
        ));
    }
    tasks
}
