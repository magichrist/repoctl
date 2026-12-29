//! Rendering tests for Human, JSON, and SARIF 2.1.0 outputs.

use serde_json::{json, Value};

use repoctl::error::{Diagnostic, ErrorClass, Severity};
use repoctl::model::{
    BaselineStatus, Finding, KaizenReport, OutputFormat, RuleCategory, RunReport, RunStatus,
    TaskKind, TaskResult, TaskStatus,
};

use crate::{sample_context, sample_project, sample_run, tool};

fn test_diagnostic(
    label: &str,
    severity: Severity,
    path: Option<&str>,
    line: Option<u32>,
) -> Diagnostic {
    Diagnostic {
        class: ErrorClass::PolicyViolation,
        severity,
        message: format!("message for {label}"),
        path: path.map(str::to_string),
        line,
        rationale: Some("why it matters".to_string()),
        remediation: Some("fix it".to_string()),
        baseline_status: None,
        skipped: false,
        tool: None,
    }
}

#[test]
fn render_run_human_json_and_verbose() {
    let mut run = sample_run(RunStatus::Failed);
    run.tasks[0].status = TaskStatus::Failed;
    // Keep one passing task so all three status markers appear in human output.
    run.tasks.push(TaskResult {
        task_id: "docs".to_string(),
        label: "documentation check".to_string(),
        kind: TaskKind::Documentation,
        status: TaskStatus::Passed,
        exit_code: Some(0),
        stdout: "docs ok".to_string(),
        stderr: String::new(),
        duration_ms: 3,
        tool_version: None,
        command: None,
        diagnostics: vec![],
    });
    run.diagnostics.push(test_diagnostic(
        "unexpected log file",
        Severity::High,
        Some("src/app.rs"),
        Some(9),
    ));

    let human = repoctl::report::render_run(&run, OutputFormat::Human, false, true).unwrap();
    assert!(human.contains("[PASS]"));
    assert!(human.contains("[FAIL] rustfmt check"));
    assert!(human.contains("[SKIP] optional secret scan"));
    assert!(human.contains("message for unexpected log file"));
    assert!(!human.contains('\u{1b}'));

    let verbose = repoctl::report::render_run(&run, OutputFormat::Human, true, true).unwrap();
    assert!(verbose.contains("cargo fmt --check"));
    assert!(verbose.contains("formatted ok"));
    assert!(verbose.contains("optional scanner missing"));
    assert!(verbose.contains("rationale: why it matters"));
    assert_eq!(
        human,
        repoctl::report::render_run(&run, OutputFormat::Human, false, false).unwrap()
    );

    let json_out = repoctl::report::render_run(&run, OutputFormat::Json, false, true).unwrap();
    let parsed: RunReport = serde_json::from_str(&json_out).unwrap();
    assert_eq!(parsed.status, RunStatus::Failed);
    assert_eq!(parsed.tasks.len(), 3);
    assert_eq!(parsed.diagnostics.len(), 1);
    assert!(!json_out.contains("\"id\""));
    assert!(!json_out.contains("TOOL00"));
}

#[test]
fn sarif_structure_rules_levels_and_locations() {
    let mut run = sample_run(RunStatus::Failed);
    run.diagnostics = vec![
        test_diagnostic(
            "first policy issue",
            Severity::Critical,
            Some("src/a.rs"),
            Some(12),
        ),
        test_diagnostic(
            "second policy issue",
            Severity::High,
            Some("dir with spaces/b.rs"),
            None,
        ),
        test_diagnostic("third policy issue", Severity::Medium, None, None),
        test_diagnostic("fourth policy issue", Severity::Low, None, None),
        test_diagnostic("fifth policy issue", Severity::Info, None, None),
    ];
    let out = repoctl::report::render_run(&run, OutputFormat::Sarif, false, true).unwrap();
    let sarif: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        sarif["$schema"],
        "https://json.schemastore.org/sarif-2.1.0.json"
    );
    assert_eq!(sarif["version"], "2.1.0");
    let driver = &sarif["runs"][0]["tool"]["driver"];
    assert_eq!(driver["name"], "repoctl");
    let rules = driver["rules"].as_array().unwrap();
    // Rules are keyed by human-readable diagnostic class, never opaque codes.
    assert_eq!(rules.len(), 2);
    assert!(rules.iter().any(|r| r["id"] == "policy_violation"));
    assert!(rules
        .iter()
        .any(|r| r["shortDescription"]["text"] == "message for first policy issue"));

    let results = sarif["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 6);
    let levels: Vec<&str> = results
        .iter()
        .map(|r| r["level"].as_str().unwrap())
        .collect();
    // Five policy diagnostics (error, error, warning, note, note) plus the
    // skipped config diagnostic (high -> error).
    assert_eq!(
        levels,
        vec!["error", "error", "warning", "note", "note", "error"]
    );
    assert_eq!(results[0]["ruleId"], "policy_violation");
    assert_eq!(
        results[0]["message"]["text"],
        "message for first policy issue"
    );
    assert!(results[0]["properties"].get("diagnosticId").is_none());
    assert_eq!(
        results[0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "src/a.rs"
    );
    assert_eq!(
        results[0]["locations"][0]["physicalLocation"]["region"]["startLine"],
        12
    );
    assert_eq!(
        results[1]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "dir with spaces/b.rs"
    );
    assert!(results[1]["locations"][0]["physicalLocation"]["region"].is_null());
    assert!(results[2]["locations"].is_null());
    assert!(!out.contains("POL00"));
    assert!(!out.contains("TOOL00"));

    let empty = repoctl::report::to_sarif(&[]);
    assert_eq!(empty["version"], "2.1.0");
    assert_eq!(empty["runs"][0]["tool"]["driver"]["rules"], json!([]));
    assert_eq!(empty["runs"][0]["results"], json!([]));
}

#[test]
fn render_kaizen_human_json_sarif() {
    let new_finding = Finding::new(
        "KZN-STRUCTURE001",
        RuleCategory::Structure,
        Severity::High,
        "src/accidental.txt",
        "accidental file",
    )
    .with_line(3)
    .with_remediation("remove file");
    let mut baseline_finding = Finding::new(
        "KZN-SOURCE002",
        RuleCategory::Source,
        Severity::Low,
        "src/legacy.rs",
        "legacy complexity",
    );
    baseline_finding.baseline_status = BaselineStatus::Baseline;
    let report = KaizenReport {
        findings: vec![new_finding, baseline_finding],
        baseline_count: 1,
        new_violations: 1,
        fixed_violations: 0,
        stale_baseline_entries: 0,
        expired_exceptions: 0,
        passed: false,
        rules_evaluated: vec!["KZN-STRUCTURE001".to_string()],
    };

    let human = repoctl::report::render_kaizen(&report, OutputFormat::Human, false, true).unwrap();
    assert!(human.contains("[FAIL] (high):"));
    assert!(human.contains("[SKIP] (low):"));
    assert!(human.contains("src/accidental.txt:3"));
    assert!(human.contains("remediation: remove file"));
    assert!(!human.contains("KZN-"));
    let verbose = repoctl::report::render_kaizen(&report, OutputFormat::Human, true, true).unwrap();
    assert!(verbose.contains("fingerprint:"));
    assert!(!verbose.contains("KZN-"));

    let json_out =
        repoctl::report::render_kaizen(&report, OutputFormat::Json, false, true).unwrap();
    let parsed: KaizenReport = serde_json::from_str(&json_out).unwrap();
    assert_eq!(parsed.findings.len(), 2);
    assert!(!parsed.passed);
    assert!(!json_out.contains("KZN-"));
    assert!(!json_out.contains("rule_id"));
    assert!(!json_out.contains("rules_evaluated"));

    let sarif_out =
        repoctl::report::render_kaizen(&report, OutputFormat::Sarif, false, true).unwrap();
    let sarif: Value = serde_json::from_str(&sarif_out).unwrap();
    assert_eq!(sarif["version"], "2.1.0");
    assert_eq!(sarif["runs"][0]["results"].as_array().unwrap().len(), 2);
    assert!(!sarif_out.contains("KZN-"));
}

#[test]
fn detect_doctor_agent_fall_back_to_json_for_sarif() {
    let project = sample_project();
    let detect_sarif = repoctl::report::render_detect(&project, OutputFormat::Sarif).unwrap();
    let detect_json = repoctl::report::render_detect(&project, OutputFormat::Json).unwrap();
    assert_eq!(detect_sarif, detect_json);
    let parsed_project: repoctl::model::Project = serde_json::from_str(&detect_sarif).unwrap();
    assert_eq!(parsed_project.name, "repoctl");
    let detect_human = repoctl::report::render_detect(&project, OutputFormat::Human).unwrap();
    assert!(detect_human.contains("Languages:"));
    assert!(detect_human.contains("rust"));

    let statuses = vec![
        tool("rustfmt", "rustfmt", true, true),
        tool("pyright", "pyright", false, true),
        tool("ruff", "ruff", false, false),
    ];
    let doctor_sarif = repoctl::report::render_doctor(&statuses, OutputFormat::Sarif).unwrap();
    assert_eq!(
        doctor_sarif,
        repoctl::report::render_doctor(&statuses, OutputFormat::Json).unwrap()
    );
    let doctor_human = repoctl::report::render_doctor(&statuses, OutputFormat::Human).unwrap();
    assert!(doctor_human.contains("[PASS] rustfmt"));
    assert!(doctor_human.contains("[FAIL] pyright"));
    assert!(doctor_human.contains("[SKIP] ruff"));

    let ctx = sample_context();
    let agent_sarif = repoctl::report::render_agent(&ctx, OutputFormat::Sarif).unwrap();
    assert_eq!(
        agent_sarif,
        repoctl::report::render_agent(&ctx, OutputFormat::Json).unwrap()
    );
    let agent_human = repoctl::report::render_agent(&ctx, OutputFormat::Human).unwrap();
    assert_eq!(agent_human, repoctl::agent::context::render_markdown(&ctx));
}

#[test]
fn render_error_all_formats() {
    let diag = Diagnostic::policy("policy violated")
        .with_path("src/main.rs")
        .with_remediation("update the code");
    let human = repoctl::report::render_error(&diag, OutputFormat::Human, true).unwrap();
    assert!(human.contains("[FAIL] (high/policy_violation):"));
    assert!(human.contains("policy_violation"));
    assert!(human.contains("src/main.rs"));
    assert!(human.contains("remediation: update the code"));
    assert_eq!(
        human,
        repoctl::report::render_error(&diag, OutputFormat::Human, true).unwrap()
    );

    let long = Diagnostic::config(
        "configuration error: init requires a Git repository (.git not found).\nRun 'git init' first.",
    )
    .with_remediation("install git first");
    let compact = repoctl::report::render_error(&long, OutputFormat::Human, false).unwrap();
    assert!(!compact.contains("configuration error:"), "{compact}");
    assert!(
        compact.contains("init requires a Git repository"),
        "{compact}"
    );
    assert!(
        compact.contains("remediation: install git first"),
        "{compact}"
    );

    let json_out = repoctl::report::render_error(&diag, OutputFormat::Json, true).unwrap();
    let parsed: Diagnostic = serde_json::from_str(&json_out).unwrap();
    assert_eq!(parsed.message, "policy violated");
    assert_eq!(parsed.remediation.as_deref(), Some("update the code"));
    assert!(!json_out.contains("\"id\""));

    let sarif_out = repoctl::report::render_error(&diag, OutputFormat::Sarif, true).unwrap();
    let sarif: Value = serde_json::from_str(&sarif_out).unwrap();
    assert_eq!(sarif["version"], "2.1.0");
    assert_eq!(sarif["runs"][0]["results"][0]["ruleId"], "policy_violation");
    assert_eq!(sarif["runs"][0]["results"][0]["level"], "error");
}

#[test]
fn render_run_sarif_includes_task_diagnostics() {
    let mut run = sample_run(RunStatus::Failed);
    run.tasks.push(TaskResult {
        task_id: "lint".to_string(),
        label: "ruff check".to_string(),
        kind: TaskKind::Lint,
        status: TaskStatus::Failed,
        exit_code: Some(1),
        stdout: String::new(),
        stderr: "E501".to_string(),
        duration_ms: 5,
        tool_version: None,
        command: Some(vec!["ruff".to_string(), "check".to_string()]),
        diagnostics: vec![test_diagnostic(
            "lint failure",
            Severity::Medium,
            Some("src/mod.rs"),
            Some(7),
        )],
    });
    let out = repoctl::report::render_run(&run, OutputFormat::Sarif, false, true).unwrap();
    let sarif: Value = serde_json::from_str(&out).unwrap();
    let results = sarif["runs"][0]["results"].as_array().unwrap();
    // sample_run carries a skipped config diagnostic; the failed lint task adds a warning.
    assert_eq!(results.len(), 2);
    let lint = results
        .iter()
        .find(|r| r["message"]["text"] == "message for lint failure")
        .unwrap();
    assert_eq!(lint["ruleId"], "policy_violation");
    assert_eq!(lint["level"], "warning");
}
