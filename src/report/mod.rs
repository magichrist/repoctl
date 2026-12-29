//! Human, JSON, and SARIF 2.1.0 rendering for all report types.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::error::{Diagnostic, Result, Severity};
use crate::model::{
    findings_to_diagnostics, to_pretty_json, AgentContext, BaselineStatus, KaizenReport,
    OutputFormat, Project, RunReport, RunStatus, TaskStatus, ToolStatus,
};

/// Render a task execution report.
pub fn render_run(
    report: &RunReport,
    format: OutputFormat,
    verbose: bool,
    no_color: bool,
) -> Result<String> {
    match format {
        OutputFormat::Json => to_pretty_json(report),
        OutputFormat::Sarif => {
            let mut diagnostics = report.diagnostics.clone();
            for task in &report.tasks {
                diagnostics.extend(task.diagnostics.iter().cloned());
            }
            serde_json::to_string_pretty(&to_sarif(&diagnostics))
                .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))
        }
        OutputFormat::Human => {
            let mut out = String::new();
            for task in &report.tasks {
                let marker = match task.status {
                    TaskStatus::Passed => "[PASS]",
                    TaskStatus::Failed | TaskStatus::Cancelled => "[FAIL]",
                    TaskStatus::Skipped => "[SKIP]",
                };
                out.push_str(&format!("{marker} {}\n", compact_label(&task.label)));
                if verbose {
                    if let Some(command) = &task.command {
                        out.push_str(&format!("  command: {}\n", command.join(" ")));
                    }
                    if !task.stdout.trim().is_empty() {
                        push_indented(&mut out, "stdout", &task.stdout);
                    }
                    if !task.stderr.trim().is_empty() {
                        push_indented(&mut out, "stderr", &task.stderr);
                    }
                    for diag in &task.diagnostics {
                        format_diagnostic_line(&mut out, diag, verbose, no_color);
                    }
                }
            }
            out.push_str(&render_run_summary(report, verbose, no_color));
            Ok(out)
        }
    }
}

/// Render the status line, summary, and diagnostics without repeating task
/// lines that were already streamed as each task finished.
pub fn render_run_compact(
    report: &RunReport,
    format: OutputFormat,
    verbose: bool,
    no_color: bool,
) -> Result<String> {
    match format {
        OutputFormat::Json => to_pretty_json(report),
        OutputFormat::Sarif => render_run(report, format, verbose, no_color),
        OutputFormat::Human => Ok(render_run_summary(report, verbose, no_color)),
    }
}

fn render_run_summary(report: &RunReport, verbose: bool, no_color: bool) -> String {
    let status = match report.status {
        RunStatus::Passed => "passed",
        RunStatus::Failed => "failed",
        RunStatus::Partial => "partial",
        RunStatus::Cancelled => "cancelled",
    };
    let mut out = format!("repoctl {}: {status}\n", report.command);
    out.push_str(&format!(
        "Summary: passed: {}, failed: {}, skipped: {}, cancelled: {}\n",
        report.summary.passed,
        report.summary.failed,
        report.summary.skipped,
        report.summary.cancelled
    ));
    for diag in &report.diagnostics {
        format_diagnostic_line(&mut out, diag, verbose, no_color);
    }
    out
}

/// Render the Kaizen ratchet report.
pub fn render_kaizen(
    report: &KaizenReport,
    format: OutputFormat,
    verbose: bool,
    no_color: bool,
) -> Result<String> {
    match format {
        OutputFormat::Json => to_pretty_json(report),
        OutputFormat::Sarif => {
            let diagnostics = findings_to_diagnostics(&report.findings, !report.passed);
            serde_json::to_string_pretty(&to_sarif(&diagnostics))
                .map_err(|e| crate::error::RepoctlError::Internal(e.to_string()))
        }
        OutputFormat::Human => {
            let mut out = String::new();
            out.push_str(&format!(
                "Kaizen: {} (findings: {}, baseline: {}, new: {}, fixed: {}, stale baseline: {}, expired exceptions: {}, rules evaluated: {})\n",
                status_word(report.passed),
                report.findings.len(),
                report.baseline_count,
                report.new_violations,
                report.fixed_violations,
                report.stale_baseline_entries,
                report.expired_exceptions,
                report.rules_evaluated.len()
            ));
            if report.findings.is_empty() {
                out.push_str("[PASS] no findings\n");
            } else {
                for finding in &report.findings {
                    let exempted = finding.baseline_status == BaselineStatus::Baseline
                        || finding.exception.is_some();
                    let marker = if exempted { "[SKIP]" } else { "[FAIL]" };
                    let location = location_suffix(&finding.path, finding.line);
                    out.push_str(&format!(
                        "{marker} ({}): {}{location}\n",
                        finding.severity, finding.message,
                    ));
                    if verbose {
                        if !finding.rationale.is_empty() {
                            out.push_str(&format!("  rationale: {}\n", finding.rationale));
                        }
                        out.push_str(&format!(
                            "  baseline status: {}; fingerprint: {}\n",
                            finding.baseline_status.as_str(),
                            finding.fingerprint
                        ));
                    }
                    if !finding.remediation.is_empty() {
                        out.push_str(&format!("  remediation: {}\n", finding.remediation));
                    }
                }
            }
            let _ = no_color;
            Ok(out)
        }
    }
}

/// Render project detection results.
pub fn render_detect(project: &Project, format: OutputFormat) -> Result<String> {
    match format {
        OutputFormat::Json | OutputFormat::Sarif => to_pretty_json(project),
        OutputFormat::Human => {
            let mut out = String::new();
            out.push_str(&format!("Project: {}\n", project.name));
            out.push_str(&format!(
                "Root: {}\n",
                project.root.to_string_lossy().replace('\\', "/")
            ));
            out.push_str("Languages:\n");
            if project.languages.is_empty() {
                out.push_str("- none\n");
            } else {
                for detection in &project.languages {
                    let manifests = if detection.manifest_paths.is_empty() {
                        String::new()
                    } else {
                        format!("; manifests: {}", detection.manifest_paths.join(", "))
                    };
                    out.push_str(&format!(
                        "- {} (confidence: {:.2}, files: {}{manifests})\n",
                        detection.language, detection.confidence, detection.file_count
                    ));
                }
            }
            out.push_str("Packages:\n");
            if project.packages.is_empty() {
                out.push_str("- none\n");
            } else {
                for pkg in &project.packages {
                    out.push_str(&format!(
                        "- {} ({}, {})\n",
                        pkg.name, pkg.language, pkg.root
                    ));
                }
            }
            out.push_str("Workspaces:\n");
            if project.workspaces.is_empty() {
                out.push_str("- none\n");
            } else {
                for ws in &project.workspaces {
                    out.push_str(&format!(
                        "- {} ({}): {}\n",
                        ws.root,
                        ws.kind,
                        ws.members.join(", ")
                    ));
                }
            }
            out.push_str(&format!(
                "Files: total {}, source {}, tests {}, configuration {}, generated {}, vendored {}, build_output {}, unknown {}\n",
                project.counts.total,
                project.counts.source,
                project.counts.tests,
                project.counts.configuration,
                project.counts.generated,
                project.counts.vendored,
                project.counts.build_output,
                project.counts.unknown
            ));
            if !project.excluded.is_empty() {
                out.push_str(&format!("Excluded: {}\n", project.excluded.join(", ")));
            }
            Ok(out)
        }
    }
}

/// Render toolchain doctor results.
pub fn render_doctor(statuses: &[ToolStatus], format: OutputFormat) -> Result<String> {
    match format {
        OutputFormat::Json | OutputFormat::Sarif => to_pretty_json(&statuses),
        OutputFormat::Human => {
            let mut out = String::new();
            out.push_str("Tool statuses:\n");
            for status in statuses {
                let marker = if status.available {
                    "[PASS]"
                } else if status.required {
                    "[FAIL]"
                } else {
                    "[SKIP]"
                };
                let detail = if status.available {
                    status
                        .version
                        .as_deref()
                        .and_then(|v| v.lines().next())
                        .map(|v| v.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
                        .filter(|v| !v.is_empty())
                        .unwrap_or_else(|| "available".to_string())
                } else {
                    match &status.install_hint {
                        Some(hint) if !hint.is_empty() => {
                            let short = hint.split(['.', '(']).next().unwrap_or(hint).trim();
                            format!("missing; {short}")
                        }
                        _ => "missing".to_string(),
                    }
                };
                out.push_str(&format!(
                    "{marker} {} ({}): {detail}\n",
                    status.name, status.command
                ));
            }
            Ok(out)
        }
    }
}

/// Render an agent context packet.
pub fn render_agent(ctx: &AgentContext, format: OutputFormat) -> Result<String> {
    match format {
        OutputFormat::Json | OutputFormat::Sarif => to_pretty_json(ctx),
        OutputFormat::Human => Ok(crate::agent::context::render_markdown(ctx)),
    }
}

/// Render a single normalized diagnostic.
pub fn render_error(diag: &Diagnostic, format: OutputFormat, no_color: bool) -> Result<String> {
    match format {
        OutputFormat::Json => to_pretty_json(diag),
        OutputFormat::Sarif => serde_json::to_string_pretty(&to_sarif(std::slice::from_ref(diag)))
            .map_err(|e| crate::error::RepoctlError::Internal(e.to_string())),
        OutputFormat::Human => {
            let mut out = String::new();
            format_diagnostic_line(&mut out, diag, true, no_color);
            Ok(out)
        }
    }
}

/// Build a valid SARIF 2.1.0 document from normalized diagnostics.
pub fn to_sarif(diagnostics: &[Diagnostic]) -> Value {
    let mut rules_by_id: BTreeMap<String, &Diagnostic> = BTreeMap::new();
    for diag in diagnostics {
        let rule_id = rule_key(diag);
        rules_by_id.entry(rule_id).or_insert(diag);
    }
    let rules: Vec<Value> = rules_by_id
        .iter()
        .map(|(id, diag)| {
            let description = diag.message.lines().next().unwrap_or(id).trim();
            let mut rule = json!({
                "id": id,
                "name": id,
                "shortDescription": { "text": if description.is_empty() { id.clone() } else { description.to_string() } },
                "properties": {
                    "class": diag.class.as_str()
                }
            });
            if let Some(remediation) = &diag.remediation {
                rule["help"] = json!({ "text": remediation });
            }
            rule
        })
        .collect();

    let results: Vec<Value> = diagnostics
        .iter()
        .map(|diag| {
            let mut result = json!({
                "ruleId": rule_key(diag),
                "level": sarif_level(diag.severity),
                "message": { "text": diag.message },
                "properties": {
                    "class": diag.class.as_str(),
                    "severity": diag.severity.as_str()
                }
            });
            if diag.skipped {
                result["properties"]["skipped"] = json!(true);
            }
            if let Some(path) = &diag.path {
                let uri = path.replace('\\', "/");
                if !uri.is_empty() {
                    let mut physical = json!({
                        "artifactLocation": { "uri": uri }
                    });
                    if let Some(line) = diag.line {
                        physical["region"] = json!({ "startLine": line });
                    }
                    result["locations"] = json!([{ "physicalLocation": physical }]);
                }
            }
            result
        })
        .collect();

    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "repoctl",
                    "rules": rules
                }
            },
            "results": results
        }]
    })
}

fn rule_key(diag: &Diagnostic) -> String {
    diag.class.as_str().to_string()
}

fn sarif_level(severity: Severity) -> &'static str {
    match severity {
        Severity::Critical | Severity::High => "error",
        Severity::Medium => "warning",
        Severity::Low | Severity::Info => "note",
    }
}

fn status_word(passed: bool) -> &'static str {
    if passed {
        "passed"
    } else {
        "failed"
    }
}

fn location_suffix(path: &str, line: Option<u32>) -> String {
    let normalized = path.replace('\\', "/");
    if normalized.is_empty() {
        return String::new();
    }
    match line {
        Some(line) => format!(" ({normalized}:{line})"),
        None => format!(" ({normalized})"),
    }
}

/// Keep diagnostic lines short and single-line: drop class-prefix echoes and
/// collapse long tool stderr tails; full details remain available with `-v`.
fn concise_message(message: &str) -> String {
    let trimmed = message.trim();
    let body = [
        "configuration error: ",
        "policy violation: ",
        "tool execution failed: ",
        "required tool missing: ",
        "unsupported project: ",
        "internal error: ",
    ]
    .into_iter()
    .find_map(|prefix| trimmed.strip_prefix(prefix))
    .unwrap_or(trimmed);
    let first_line = body.lines().next().unwrap_or("").trim();
    let compact = compact_phrase(first_line);
    const MAX_CHARS: usize = 120;
    if compact.chars().count() > MAX_CHARS {
        format!("{}…", compact.chars().take(MAX_CHARS).collect::<String>())
    } else {
        compact
    }
}

fn compact_phrase(line: &str) -> String {
    // Collapse verbose tool/skip boilerplate while keeping the useful fact.
    let line = match line.strip_prefix("Skipped task '") {
        Some(rest) => rest
            .split_once("': ")
            .map(|(_, reason)| reason)
            .unwrap_or(line),
        None => line,
    };
    let line = line.replace(" was not found in PATH", " missing");
    if let Some(rest) = line.strip_prefix("Required tool '") {
        let tool = rest.split_once(" (").map(|(t, _)| t).unwrap_or(rest);
        return format!("Missing required tool '{}'", tool.trim_end_matches('\''));
    }
    if let Some(rest) = line.strip_prefix("Optional tool '") {
        let tool = rest.split_once(" (").map(|(t, _)| t).unwrap_or(rest);
        return format!("Optional tool '{}' missing", tool.trim_end_matches('\''));
    }
    if let Some(rest) = line.strip_prefix("Tool '") {
        if let Some((tool, tail)) = rest.split_once("' failed with exit code ") {
            let code = tail
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap_or("?");
            return format!("Tool '{tool}' failed (exit {code})");
        }
    }
    line.to_string()
}

/// Shorten task labels for terminal output by dropping package/path suffixes;
/// full labels remain in JSON/SARIF.
pub fn compact_label(label: &str) -> &str {
    label.split(" (").next().unwrap_or(label).trim()
}

fn format_diagnostic_line(out: &mut String, diag: &Diagnostic, verbose: bool, no_color: bool) {
    let marker = if diag.skipped { "[SKIP]" } else { "[FAIL]" };
    out.push_str(&format!(
        "{marker} ({}/{}): {}",
        diag.severity,
        diag.class,
        concise_message(&diag.message)
    ));
    if let Some(path) = &diag.path {
        out.push_str(&location_suffix(path, diag.line));
    }
    out.push('\n');
    if verbose {
        if let Some(rationale) = &diag.rationale {
            out.push_str(&format!("  rationale: {rationale}\n"));
        }
        if let Some(remediation) = &diag.remediation {
            out.push_str(&format!("  remediation: {remediation}\n"));
        }
    }
    let _ = no_color;
}

fn push_indented(out: &mut String, label: &str, text: &str) {
    out.push_str(&format!("  {label}:\n"));
    for line in text.lines() {
        out.push_str(&format!("    {line}\n"));
    }
}
