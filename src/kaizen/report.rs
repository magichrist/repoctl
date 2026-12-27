//! Human-readable Kaizen report formatting.

use crate::model::{BaselineStatus, KaizenReport};

pub fn format_kaizen_report(report: &KaizenReport, verbose: bool) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "Kaizen: {}",
        if report.passed { "PASS" } else { "FAIL" }
    ));
    lines.push(format!(
        "new: {} | baseline: {} | fixed: {} | findings: {} | rules evaluated: {}",
        report.new_violations,
        report.baseline_count,
        report.fixed_violations,
        report.findings.len(),
        report.rules_evaluated.len()
    ));

    for finding in &report.findings {
        let location = match finding.line {
            Some(line) => format!("{}:{line}", finding.path),
            None => finding.path.clone(),
        };
        lines.push(format!(
            "[{}] [{}] {} {}: {}",
            finding.baseline_status.as_str(),
            finding.severity.as_str(),
            finding.rule_id,
            location,
            finding.message
        ));
        if !finding.rationale.is_empty() {
            lines.push(format!("  rationale: {}", finding.rationale));
        }
        if !finding.remediation.is_empty() {
            lines.push(format!("  remediation: {}", finding.remediation));
        }
        if let Some(exception) = &finding.exception {
            lines.push(format!("  exception: {exception}"));
        }
        if verbose {
            lines.push(format!(
                "  fingerprint: {} | language: {} | class: {} | baseline_eligible: {}",
                finding.fingerprint,
                finding.language.map(|l| l.as_str()).unwrap_or("n/a"),
                finding.file_class.map(|c| c.as_str()).unwrap_or("unknown"),
                finding.baseline_eligible
            ));
        }
    }

    if report.findings.is_empty() {
        lines.push("No findings.".to_string());
    }
    if verbose && !report.rules_evaluated.is_empty() {
        lines.push(format!("Rules: {}", report.rules_evaluated.join(", ")));
    }
    // Keep explicit status mention in the summary for always-failing findings.
    if report
        .findings
        .iter()
        .any(|f| f.baseline_status == BaselineStatus::AlwaysFail)
    {
        lines.push("Critical or baseline-ineligible findings always fail.".to_string());
    }

    lines.join("\n")
}
