//! Error class exit codes and `run_exit_code` prioritization.

use repoctl::commands::run_exit_code;
use repoctl::error::{
    Diagnostic, ErrorClass, Severity, EXIT_CANCELLED, EXIT_CONFIG, EXIT_INTERNAL, EXIT_OK,
    EXIT_POLICY, EXIT_TOOL_EXECUTION, EXIT_TOOL_MISSING,
};
use repoctl::model::{RunReport, RunStatus, RunSummary};

fn diagnostic(class: ErrorClass, severity: Severity, skipped: bool) -> Diagnostic {
    Diagnostic {
        id: "T001".into(),
        class,
        severity,
        message: "diagnostic".into(),
        path: None,
        line: None,
        rule_id: None,
        rationale: None,
        remediation: None,
        baseline_status: None,
        skipped,
        tool: None,
    }
}

fn report(status: RunStatus, diagnostics: Vec<Diagnostic>) -> RunReport {
    RunReport {
        command: "test".into(),
        project_root: "/tmp".into(),
        started_at: "2026-01-01T00:00:00Z".into(),
        duration_ms: 0,
        status,
        tasks: vec![],
        diagnostics,
        summary: RunSummary::default(),
    }
}

#[test]
fn error_class_exit_code_mapping() {
    assert_eq!(ErrorClass::Configuration.exit_code(), EXIT_CONFIG); // 2
    assert_eq!(ErrorClass::UnsupportedProject.exit_code(), EXIT_CONFIG); // 2
    assert_eq!(ErrorClass::MissingTool.exit_code(), EXIT_TOOL_MISSING); // 3
    assert_eq!(ErrorClass::ToolFailure.exit_code(), EXIT_TOOL_EXECUTION); // 4
    assert_eq!(ErrorClass::PolicyViolation.exit_code(), EXIT_POLICY); // 1
    assert_eq!(ErrorClass::Internal.exit_code(), EXIT_INTERNAL); // 5
    assert_eq!(ErrorClass::Cancellation.exit_code(), EXIT_CANCELLED); // 130
    assert_eq!(EXIT_OK, 0);
}

#[test]
fn run_exit_code_missing_tool_takes_priority() {
    // MissingTool outranks ToolFailure and a Failed status.
    let r = report(
        RunStatus::Failed,
        vec![
            diagnostic(ErrorClass::ToolFailure, Severity::High, false),
            diagnostic(ErrorClass::MissingTool, Severity::High, false),
        ],
    );
    assert_eq!(run_exit_code(&r), EXIT_TOOL_MISSING); // 3
}

#[test]
fn run_exit_code_tool_failure() {
    let r = report(
        RunStatus::Passed,
        vec![diagnostic(ErrorClass::ToolFailure, Severity::High, false)],
    );
    assert_eq!(run_exit_code(&r), EXIT_TOOL_EXECUTION); // 4
}

#[test]
fn run_exit_code_internal_critical_is_tool_execution() {
    let r = report(
        RunStatus::Passed,
        vec![diagnostic(ErrorClass::Internal, Severity::Critical, false)],
    );
    assert_eq!(run_exit_code(&r), EXIT_TOOL_EXECUTION); // 4
}

#[test]
fn run_exit_code_internal_non_critical_is_ok() {
    let r = report(
        RunStatus::Passed,
        vec![diagnostic(ErrorClass::Internal, Severity::High, false)],
    );
    assert_eq!(run_exit_code(&r), EXIT_OK); // 0
}

#[test]
fn run_exit_code_failed_status_is_policy() {
    let r = report(RunStatus::Failed, vec![]);
    assert_eq!(run_exit_code(&r), EXIT_POLICY); // 1
}

#[test]
fn run_exit_code_policy_violation_is_policy() {
    let r = report(
        RunStatus::Passed,
        vec![diagnostic(
            ErrorClass::PolicyViolation,
            Severity::High,
            false,
        )],
    );
    assert_eq!(run_exit_code(&r), EXIT_POLICY); // 1
}

#[test]
fn run_exit_code_configuration_is_policy() {
    let r = report(
        RunStatus::Passed,
        vec![diagnostic(ErrorClass::Configuration, Severity::High, false)],
    );
    assert_eq!(run_exit_code(&r), EXIT_POLICY); // 1
}

#[test]
fn run_exit_code_skipped_policy_violation_is_ok() {
    let r = report(
        RunStatus::Passed,
        vec![diagnostic(
            ErrorClass::PolicyViolation,
            Severity::High,
            true,
        )],
    );
    assert_eq!(run_exit_code(&r), EXIT_OK); // 0
}

#[test]
fn run_exit_code_all_ok_is_exit_ok() {
    let r = report(RunStatus::Passed, vec![]);
    assert_eq!(run_exit_code(&r), EXIT_OK); // 0
}
