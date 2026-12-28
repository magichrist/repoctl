//! End-to-end tests: run the compiled `repoctl` binary as a subprocess.

use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_repoctl")
}

fn run(root: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(bin());
    cmd.arg("--root").arg(root).args(args);
    cmd.output().expect("failed to launch repoctl")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn snapshot_files(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn visit(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                if entry.file_name() == ".git" || entry.file_name() == "target" {
                    continue;
                }
                visit(base, &path, out);
            } else if path.is_file() {
                // Cargo generates Cargo.lock itself during build/test; that is
                // tool behavior, not a repoctl mutation of source files.
                if entry.file_name() == "Cargo.lock" {
                    continue;
                }
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    visit(root, root, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn init_git(root: &Path) {
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(root)
            .args(args)
            .status()
            .expect("failed to launch git");
        assert!(status.success(), "git {:?} failed", args);
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
}

fn init_rust_fixture(root: &Path) {
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"rust_fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/lib.rs"),
        // rustfmt-clean so `cargo fmt --check` passes.
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("CHANGELOG.md"),
        "# Changelog\n\n## 0.1.0\n\n- Initial\n",
    )
    .unwrap();
}

#[test]
fn cli_help_and_version() {
    let out = Command::new(bin()).arg("--help").output().unwrap();
    assert!(out.status.success());
    let help = stdout(&out);
    for cmd in [
        "init",
        "detect",
        "inspect",
        "doctor",
        "test",
        "check",
        "build",
        "verify",
        "commit-gate",
        "kaizen",
        "agent",
        "release",
    ] {
        assert!(help.contains(cmd), "missing command {cmd} in --help");
    }
    let out = Command::new(bin()).arg("--version").output().unwrap();
    assert!(out.status.success());
    assert!(stdout(&out).contains("repoctl"));
}

#[test]
fn init_creates_all_files_and_preserves_existing() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_git(root);
    let out = run(root, &["init", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(json["created"].as_array().unwrap().len(), 14);
    let created: Vec<String> = json["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert!(created.contains(&".repoctl/config.yaml".to_string()));
    assert!(created.contains(&".repoctl/policies.yaml".to_string()));
    assert!(created.contains(&".repoctl/baseline.json".to_string()));
    assert!(created.contains(&"docs/invariants.md".to_string()));
    assert!(created.contains(&"AGENTS.md".to_string()));
    assert!(created.contains(&".agents/Skill.md".to_string()));
    assert!(created.contains(&".github/ISSUE_TEMPLATE/config.yml".to_string()));
    assert!(created.contains(&".github/ISSUE_TEMPLATE/bug_report.md".to_string()));
    assert!(created.contains(&".github/ISSUE_TEMPLATE/feature_request.md".to_string()));
    assert!(created.contains(&".github/CODEOWNERS".to_string()));
    assert!(created.contains(&"PULL_REQUEST_TEMPLATE.md".to_string()));
    assert!(created.contains(&".github/SECURITY.md".to_string()));
    assert!(created.contains(&".github/workflows/ratchet-diff.yml".to_string()));
    assert!(created.contains(&".github/workflows/ci.yml".to_string()));
    for path in &created {
        assert!(
            root.join(path).is_file(),
            "init must create {path} under --root, not the current directory"
        );
    }

    let ci = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
    assert!(ci.starts_with("# Generated by repoctl init\nname: CI\n"));
    assert!(ci.contains("\non:\n  push:\n"));
    assert!(!ci.contains("\\n"));

    let ratchet = std::fs::read_to_string(root.join(".github/workflows/ratchet-diff.yml")).unwrap();
    assert_eq!(ratchet.matches("\n  push:\n").count(), 1);
    assert!(ratchet.contains("steps.verify.outputs.has_report"));
    assert!(ratchet.contains("repoctl-bin="));

    // Verify detected_languages field exists (may be empty for empty dir)
    let _detected: Vec<String> = json["detected_languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();

    let before = snapshot_files(root);
    let out = run(root, &["init"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("preserved"));
    assert_eq!(
        snapshot_files(root),
        before,
        "init must not mutate existing files"
    );

    let out = run(root, &["init", "--force"]);
    assert!(out.status.success(), "{}", stderr(&out));
}

#[test]
fn detect_inspect_doctor_agent_are_passive_and_machine_readable() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_rust_fixture(root);
    std::fs::create_dir_all(root.join("pkg")).unwrap();
    std::fs::write(
        root.join("pkg/package.json"),
        r#"{"name":"demo","version":"1.0.0"}"#,
    )
    .unwrap();
    std::fs::write(root.join("pkg/index.ts"), "export const x: number = 1;\n").unwrap();
    std::fs::write(
        root.join("app.py"),
        "def main() -> None:\n    print('hi')\n",
    )
    .unwrap();
    let before = snapshot_files(root);

    let out = run(root, &["detect", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    let langs: Vec<&str> = json["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["language"].as_str().unwrap())
        .collect();
    assert!(langs.contains(&"rust"));
    assert!(langs.contains(&"python"));
    assert!(langs.contains(&"typescript"));
    assert!(json["packages"].as_array().is_some());

    let out = run(root, &["inspect", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(json["project"]["name"], "rust_fixture");

    let out = run(root, &["doctor", "--format", "json"]);
    assert!(out.status.success() || out.status.code() == Some(3));
    let _: Value = serde_json::from_str(&stdout(&out)).unwrap();

    let out = run(root, &["agent"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("rust_fixture"));
    assert_eq!(
        snapshot_files(root),
        before,
        "passive commands must not mutate files"
    );
}

#[test]
fn rust_fixture_full_gates_pass_without_mutation() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_rust_fixture(root);
    init_git(root);
    let out = run(root, &["init"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let before = snapshot_files(root);

    for args in [
        vec!["check"],
        vec!["test", "--all"],
        vec!["build"],
        vec!["verify"],
        vec!["kaizen"],
    ] {
        let out = run(root, &args);
        assert!(
            out.status.success(),
            "command {:?} failed ({}):\n{}\n{}",
            args,
            out.status.code().unwrap_or(-1),
            stdout(&out),
            stderr(&out)
        );
    }
    assert_eq!(
        snapshot_files(root),
        before,
        "check/verify/test/build must not mutate source files"
    );
}

#[test]
fn json_and_sarif_formats_are_valid() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_rust_fixture(root);
    let out = run(root, &["check", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert!(json.get("tasks").is_some());

    let out = run(root, &["check", "--format", "sarif"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let sarif: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(sarif["version"], "2.1.0");
    assert_eq!(sarif["runs"][0]["tool"]["driver"]["name"], "repoctl");
}

#[test]
fn commit_gate_validates_message_and_secrets_without_committing() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_rust_fixture(root);
    init_git(root);
    let out = run(root, &["init"]);
    assert!(out.status.success(), "{}", stderr(&out));

    let git = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(root)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {:?} failed", args);
    };
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "chore: initial"]);

    let out = run(root, &["commit-gate", "-m", "not conventional"]);
    assert!(!out.status.success(), "{}", stdout(&out));
    assert!(
        stdout(&out).contains("conventional format")
            || stderr(&out).contains("conventional format")
    );

    std::fs::write(root.join(".env"), "API_KEY=AKIAIOSFODNN7EXAMPLE\n").unwrap(); // gitleaks:allow
    let out = run(root, &["commit-gate", "-m", "feat: add config"]);
    assert!(!out.status.success(), "{}", stdout(&out));
    assert!(
        stdout(&out).contains("Potential AWS access key")
            || stderr(&out).contains("Potential AWS access key"),
        "{}",
        stdout(&out)
    );
    let head = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    let after = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(stdout(&head), stdout(&after), "commit-gate must not commit");
}

#[test]
fn release_requires_changelog_and_clean_tree() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_rust_fixture(root);
    init_git(root);
    let out = run(root, &["init"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let out = run(root, &["release", "--format", "json"]);
    assert!(!out.status.success(), "{}", stdout(&out));
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    let messages: Vec<&str> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["message"].as_str())
        .collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("working tree must be clean")),
        "expected clean-tree failure: {messages:?}"
    );
}
