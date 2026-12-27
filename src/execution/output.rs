//! Human-readable rendering of task results and run reports.

use std::fmt::Write;

use crate::error::Diagnostic;
use crate::model::{RunReport, RunStatus, TaskResult, TaskStatus};

fn status_tag(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Passed => "[PASS]",
        TaskStatus::Failed => "[FAIL]",
        TaskStatus::Skipped => "[SKIP]",
        TaskStatus::Cancelled => "[CANCEL]",
    }
}

fn push_diagnostics(out: &mut String, diagnostics: &[Diagnostic]) {
    for diag in diagnostics {
        let _ = writeln!(
            out,
            "  ! {} [{}] {}",
            diag.id,
            diag.severity.as_str(),
            diag.message
        );
        if let Some(remediation) = diag.remediation.as_deref().filter(|s| !s.trim().is_empty()) {
            let _ = writeln!(out, "    remediation: {remediation}");
        }
    }
}

fn push_indented(out: &mut String, label: &str, text: &str) {
    let trimmed = text.trim_end();
    if trimmed.is_empty() {
        return;
    }
    let _ = writeln!(out, "  {label}:");
    for line in trimmed.lines() {
        let _ = writeln!(out, "    {line}");
    }
}

/// Format task results with status tags, durations, diagnostics, and optional
/// verbose command/stdout/stderr details.
pub fn format_task_results(results: &[TaskResult], verbose: bool) -> String {
    let mut out = String::new();
    for result in results {
        let _ = writeln!(
            out,
            "{} {} — {} ({}ms)",
            status_tag(result.status),
            result.task_id,
            result.label,
            result.duration_ms
        );

        if verbose {
            if let Some(command) = result.command.as_ref() {
                let rendered = command
                    .iter()
                    .map(|arg| {
                        if arg.chars().any(|c| c.is_whitespace()) {
                            format!("'{arg}'")
                        } else {
                            arg.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let _ = writeln!(out, "  $ {rendered}");
            }
            if let Some(version) = result
                .tool_version
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                let _ = writeln!(out, "  version: {version}");
            }
            if let Some(code) = result.exit_code {
                let _ = writeln!(out, "  exit_code: {code}");
            }
        }

        push_diagnostics(&mut out, &result.diagnostics);

        if verbose {
            push_indented(&mut out, "stdout", &result.stdout);
            push_indented(&mut out, "stderr", &result.stderr);
        }
    }
    out
}

/// Format a full run report with a summary line, per-task lines, and failure
/// details by default.
pub fn format_run_report(report: &RunReport, verbose: bool) -> String {
    let status = match report.status {
        RunStatus::Passed => "passed",
        RunStatus::Failed => "failed",
        RunStatus::Partial => "partial",
        RunStatus::Cancelled => "cancelled",
    };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "run '{}' ({status}): {} passed, {} failed, {} skipped, {} cancelled ({}ms)",
        report.command,
        report.summary.passed,
        report.summary.failed,
        report.summary.skipped,
        report.summary.cancelled,
        report.duration_ms
    );

    out.push_str(&format_task_results(&report.tasks, verbose));
    push_diagnostics(&mut out, &report.diagnostics);
    out
}
