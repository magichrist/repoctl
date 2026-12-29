//! End-to-end tests for custom tasks, hooks, baseline hygiene, and opt-in commit.

use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_repoctl")
}

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .arg("--root")
        .arg(root)
        .args(args)
        .output()
        .expect("failed to launch repoctl")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn git(root: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .expect("failed to launch git")
}

fn init_git(root: &Path) {
    assert!(git(root, &["init", "-q"]).status.success());
    assert!(git(root, &["config", "user.email", "dev@example.com"])
        .status
        .success());
    assert!(git(root, &["config", "user.name", "Test Dev"])
        .status
        .success());
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn head(root: &Path) -> String {
    stdout(&git(root, &["rev-parse", "HEAD"]))
}

#[test]
fn custom_tasks_run_through_verify_and_fail_loudly() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_git(root);
    write(
        root,
        "docs/config.yaml",
        "version: 1\ntasks:\n  - id: custom-pass\n    command: [\"true\"]\n",
    );

    let out = run(root, &["--format", "json", "verify"]);
    assert!(out.status.success(), "{} {}", stdout(&out), stderr(&out));
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(json["status"], "passed");
    assert!(
        json["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["task_id"] == "custom-pass" && t["status"] == "passed"),
        "{}",
        stdout(&out)
    );

    write(
        root,
        "docs/config.yaml",
        "version: 1\ntasks:\n  - id: custom-fail\n    command: [\"false\"]\n",
    );
    let out = run(root, &["--format", "json", "verify"]);
    assert!(!out.status.success());
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(json["status"], "failed");
}

#[test]
fn hooks_install_status_uninstall_and_protect_foreign_hooks() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_git(root);

    let out = run(root, &["--format", "json", "hooks", "status"]);
    assert!(out.status.success());
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(json["hooks"].as_array().unwrap().len(), 2);
    assert!(json["hooks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|h| h["installed"] == false));

    let out = run(root, &["--format", "json", "hooks", "install"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert!(json["hooks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|h| h["installed"] == true && h["managed"] == true && h["executable"] == true));

    let hook = root.join(".git/hooks/pre-commit");
    std::fs::write(&hook, "#!/bin/sh\necho personal hook\n").unwrap();
    let out = run(root, &["--format", "json", "hooks", "install"]);
    assert!(!out.status.success());
    assert!(std::fs::read_to_string(&hook)
        .unwrap()
        .contains("personal hook"));

    let out = run(root, &["--format", "json", "hooks", "install", "--force"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(std::fs::read_to_string(&hook)
        .unwrap()
        .contains("# managed by repoctl"));

    let out = run(root, &["--format", "json", "hooks", "uninstall"]);
    assert!(out.status.success());
    assert!(!hook.exists());
    assert!(!root.join(".git/hooks/pre-push").exists());
}

#[test]
fn commit_gate_commit_creates_commit_only_when_all_checks_pass() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_git(root);
    write(root, "README.md", "hello\n");
    assert!(git(root, &["add", "."]).status.success());

    let out = run(
        root,
        &[
            "commit-gate",
            "--commit",
            "-m",
            "feat: add readme",
            "--format",
            "json",
        ],
    );
    assert!(out.status.success(), "{} {}", stdout(&out), stderr(&out));
    let message = stdout(&git(root, &["log", "-1", "--format=%s"]));
    assert_eq!(message.trim(), "feat: add readme");
    let baseline_head = head(root);

    // A secret in staged changes must refuse to commit.
    write(root, ".env", "API_KEY=AKIAIOSFODNN7EXAMPLE\n"); // gitleaks:allow
    assert!(git(root, &["add", "-f", ".env"]).status.success());
    let out = run(root, &["commit-gate", "--commit", "-m", "feat: bad"]);
    assert!(!out.status.success());
    assert_eq!(head(root), baseline_head);
    assert!(
        stdout(&out).contains("refused") || stderr(&out).contains("refused"),
        "{} {}",
        stdout(&out),
        stderr(&out)
    );
}

#[test]
fn commit_gate_commit_refuses_when_a_check_is_skipped() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_git(root);
    write(
        root,
        "docs/config.yaml",
        "version: 1\ntasks:\n  - id: missing-optional\n    command: [\"repoctl_nonexistent_tool_xyz\"]\n    requirement: optional\n",
    );
    write(root, "README.md", "hello\n");
    assert!(git(root, &["add", "."]).status.success());

    let out = run(
        root,
        &["commit-gate", "--commit", "-m", "feat: skipped check"],
    );
    assert!(!out.status.success());
    assert!(
        stdout(&out).contains("no skipped, failed, or cancelled")
            || stderr(&out).contains("no skipped, failed, or cancelled"),
        "{} {}",
        stdout(&out),
        stderr(&out)
    );
    assert!(
        !git(root, &["rev-parse", "--verify", "HEAD"])
            .status
            .success(),
        "must not create a commit when any check is skipped"
    );
}

#[test]
fn kaizen_explain_and_prune_fixed_manage_baseline_honestly() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_git(root);
    let stale_fp = "0123456789abcdef0123456789abcdef";
    write(
        root,
        ".repoctl/baseline.json",
        &format!(
            r#"{{"version": 1, "generated_by": "repoctl", "entries": [
                {{"rule_id": "KZN-SRC-002", "fingerprint": "{stale_fp}", "path": "src/gone.rs",
                  "severity": "medium", "message": "Function 'gone' spans 90 lines (max_function_lines 80)",
                  "first_seen": "2026-01-01"}}
            ]}}"#
        ),
    );

    let out = run(root, &["--format", "json", "kaizen", "--explain", stale_fp]);
    assert!(out.status.success(), "{}", stderr(&out));
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(json["state"], "fixed");

    let out = run(root, &["kaizen", "--prune-fixed"]);
    assert!(out.status.success(), "{} {}", stdout(&out), stderr(&out));
    assert!(stdout(&out).contains("removed 1"));
    let baseline: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join(".repoctl/baseline.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(baseline["entries"].as_array().unwrap().len(), 0);

    // Create an active finding and explain its canonical fingerprint.
    let long_fn = format!("fn big() {{\n{}}}\n", "    let _ = 1;\n".repeat(90));
    write(root, "src/lib.rs", &long_fn);
    let out = run(root, &["--format", "json", "kaizen"]);
    let report: Value = serde_json::from_str(&stdout(&out)).unwrap();
    let fp = report["findings"][0]["fingerprint"]
        .as_str()
        .unwrap_or_else(|| panic!("{}", stdout(&out)));
    let out = run(root, &["--format", "json", "kaizen", "--explain", fp]);
    assert!(out.status.success());
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(json["state"], "active");
    assert_eq!(json["baseline_status"], "new");
    assert!(json["remediation"].is_string());
}
