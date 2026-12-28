//! Agent gate validation and machine-readable validation report.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{ErrorClass, Severity};
use crate::model::{normalize_relative, KaizenReport, RunReport, RunStatus, TaskStatus};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCheck {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentValidationReport {
    pub valid: bool,
    pub checks: Vec<AgentCheck>,
    pub skipped: Vec<String>,
}

/// Validate agent completion gates and policy/baseline protections.
pub fn validate(
    root: &Path,
    run: &RunReport,
    kaizen: &KaizenReport,
    policy_files_changed: &[String],
) -> AgentValidationReport {
    let mut checks = Vec::new();

    let protected: Vec<String> = policy_files_changed
        .iter()
        .map(|p| normalize_relative(root, Path::new(p)))
        .filter(|p| {
            let normalized = p.trim_start_matches("./").replace('\\', "/");
            matches!(
                normalized.as_str(),
                "docs/policies.yaml"
                    | "docs/config.yaml"
                    | ".repoctl/policies.yaml"
                    | ".repoctl/config.yaml"
                    | ".repoctl/baseline.json"
            )
        })
        .collect();
    let policy_detail = if protected.is_empty() {
        "No policy or baseline files were modified.".to_string()
    } else {
        format!(
            "Agents may not modify policies or baseline without human review: {}",
            protected.join(", ")
        )
    };
    checks.push(AgentCheck {
        name: "policy_baseline_protection".to_string(),
        passed: protected.is_empty(),
        detail: policy_detail,
    });

    let missing_tools: Vec<String> = run
        .diagnostics
        .iter()
        .chain(run.tasks.iter().flat_map(|t| t.diagnostics.iter()))
        .filter(|d| {
            d.class == ErrorClass::MissingTool
                && matches!(d.severity, Severity::Critical | Severity::High)
        })
        .map(|d| d.tool.clone().unwrap_or_else(|| d.message.clone()))
        .collect();
    let run_passed = run.status == RunStatus::Passed && run.summary.failed == 0;
    let run_ok = run_passed && missing_tools.is_empty();
    let mut run_detail = format!(
        "run status: {}; passed: {}, failed: {}, skipped: {}, cancelled: {}",
        run_status_label(run.status),
        run.summary.passed,
        run.summary.failed,
        run.summary.skipped,
        run.summary.cancelled
    );
    if !missing_tools.is_empty() {
        run_detail.push_str(&format!(
            "; critical missing tools: {}",
            missing_tools.join(", ")
        ));
    }
    checks.push(AgentCheck {
        name: "run_status".to_string(),
        passed: run_ok,
        detail: run_detail,
    });

    checks.push(AgentCheck {
        name: "kaizen_ratchet".to_string(),
        passed: kaizen.passed,
        detail: format!(
            "kaizen passed: {}; findings: {}, baseline: {}, new: {}, fixed: {}",
            kaizen.passed,
            kaizen.findings.len(),
            kaizen.baseline_count,
            kaizen.new_violations,
            kaizen.fixed_violations
        ),
    });

    let skipped: Vec<String> = run
        .tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Skipped)
        .map(|t| {
            let reason = t
                .diagnostics
                .first()
                .map(|d| d.message.clone())
                .unwrap_or_else(|| "no reason provided".to_string());
            format!("{}: {}", t.label, reason)
        })
        .collect();

    let valid = checks.iter().all(|c| c.passed);
    AgentValidationReport {
        valid,
        checks,
        skipped,
    }
}

fn run_status_label(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Passed => "passed",
        RunStatus::Failed => "failed",
        RunStatus::Partial => "partial",
        RunStatus::Cancelled => "cancelled",
    }
}
