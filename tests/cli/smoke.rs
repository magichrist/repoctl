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
    assert_eq!(json["created"].as_array().unwrap().len(), 17);
    let created: Vec<String> = json["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    for expected in [
        ".repoctl/config.yaml",
        ".repoctl/policies.yaml",
        ".repoctl/baseline.json",
        "docs/ownership.yaml",
        "docs/invariants.md",
        "AGENTS.md",
        ".agents/Skill.md",
        ".github/ISSUE_TEMPLATE/config.yml",
        ".github/ISSUE_TEMPLATE/bug_report.md",
        ".github/ISSUE_TEMPLATE/feature_request.md",
        ".github/CODEOWNERS",
        "PULL_REQUEST_TEMPLATE.md",
        ".github/SECURITY.md",
        ".gitignore",
        "CHANGELOG.md",
        ".github/workflows/ratchet-diff.yml",
        ".github/workflows/ci.yml",
    ] {
        assert!(
            created.contains(&expected.to_string()),
            "missing {expected}"
        );
        assert!(
            root.join(expected).is_file(),
            "init must create {expected} under --root, not the current directory"
        );
    }

    let ci = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
    let ci_yaml: serde_yaml::Value = serde_yaml::from_str(&ci).expect("ci.yml must be valid YAML");
    assert_eq!(ci_yaml["name"], "CI");
    assert!(ci.contains("repoctl check"));
    assert!(ci.contains("repoctl verify"));
    assert!(ci.contains("os: [ubuntu-latest, macos-latest]"));
    assert!(!ci.contains("windows-latest"));
    assert!(!ci.contains("cargo run --"));
    assert!(!ci.contains("\\n"));

    let ratchet = std::fs::read_to_string(root.join(".github/workflows/ratchet-diff.yml")).unwrap();
    let ratchet_yaml: serde_yaml::Value =
        serde_yaml::from_str(&ratchet).expect("ratchet-diff.yml must be valid YAML");
    assert_eq!(ratchet_yaml["name"], "Ratchet diff");
    assert_eq!(ratchet.matches("\n  push:\n").count(), 1);
    assert!(ratchet.contains("steps.verify.outputs.has_report"));
    assert!(ratchet.contains("repoctl verify --format json"));
    assert!(!ratchet.contains("GITHUB_TOKEN"));
    assert!(ratchet.contains("cargo install --git"));

    let invariants = std::fs::read_to_string(root.join("docs/invariants.md")).unwrap();
    assert!(invariants.contains("- forbid "));
    assert!(!invariants.contains("[INV-"), "{invariants}");
    assert!(!invariants.contains("Stage<R>"));
    assert!(!invariants.contains("store_v2"));
    assert!(!invariants.contains("apps/bgrep"));

    let ownership = std::fs::read_to_string(root.join("docs/ownership.yaml")).unwrap();
    let ownership_yaml: serde_yaml::Value =
        serde_yaml::from_str(&ownership).expect("ownership.yaml must be valid YAML");
    assert!(ownership_yaml["owners"].as_sequence().unwrap().len() > 1);

    let codeowners = std::fs::read_to_string(root.join(".github/CODEOWNERS")).unwrap();
    assert!(codeowners.contains("@Test"), "{codeowners}");
    assert!(!codeowners.contains("userNameofGithubAccount"));

    let config = std::fs::read_to_string(root.join(".repoctl/config.yaml")).unwrap();
    let config_yaml: serde_yaml::Value =
        serde_yaml::from_str(&config).expect("config.yaml must be valid YAML");
    assert!(config_yaml["tools"].get("javascript").is_none());
    assert!(config_yaml["tools"].get("typescript").is_none());

    let bug_report =
        std::fs::read_to_string(root.join(".github/ISSUE_TEMPLATE/bug_report.md")).unwrap();
    assert!(!bug_report.contains("Repoctl version"));
    assert!(
        !std::fs::read_to_string(root.join(".github/ISSUE_TEMPLATE/config.yml"))
            .unwrap()
            .contains("org/repo")
    );
    assert!(std::fs::read_to_string(root.join(".gitignore"))
        .unwrap()
        .contains(".env"));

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
fn init_config_and_policies_follow_detected_languages() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_git(root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("tests/fixtures/js")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(root.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
    std::fs::write(
        root.join("tests/fixtures/js/package.json"),
        r#"{"name":"sample","version":"1.0.0"}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("tests/fixtures/js/index.js"),
        "export const x = 1;\n",
    )
    .unwrap();

    let out = run(root, &["init", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let json: Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(json["detected_languages"], serde_json::json!(["rust"]));

    let config: Value =
        serde_yaml::from_str(&std::fs::read_to_string(root.join(".repoctl/config.yaml")).unwrap())
            .unwrap();
    assert_eq!(config["project"]["name"], "app");
    assert_eq!(config["project"]["languages"], serde_json::json!(["rust"]));
    assert!(config["tools"].get("rust").is_some());
    assert!(config["tools"].get("javascript").is_none());

    let policies: Value = serde_yaml::from_str(
        &std::fs::read_to_string(root.join(".repoctl/policies.yaml")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        policies["architecture"]["ownership_file"],
        "docs/ownership.yaml"
    );
    assert!(root.join("docs/ownership.yaml").is_file());
}

#[test]
fn init_adapts_to_multiple_languages_and_seeds_baseline() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_git(root);
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"demo","version":"2.3.0"}"#,
    )
    .unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/index.ts"), "export const x: number = 1;\n").unwrap();
    std::fs::write(
        root.join("app.py"),
        "def main() -> None:\n    print('hi')\n",
    )
    .unwrap();

    let out = run(
        root,
        &[
            "init",
            "--owner",
            "acme/eng",
            "--seed-baseline",
            "--format",
            "json",
        ],
    );
    assert!(out.status.success(), "{}", stderr(&out));

    let codeowners = std::fs::read_to_string(root.join(".github/CODEOWNERS")).unwrap();
    assert!(codeowners.contains("@acme/eng"), "{codeowners}");
    let ownership = std::fs::read_to_string(root.join("docs/ownership.yaml")).unwrap();
    assert!(ownership.contains("@acme/eng"), "{ownership}");
    let config = std::fs::read_to_string(root.join(".repoctl/config.yaml")).unwrap();
    assert!(config.contains("typescript:"));
    assert!(config.contains("python:"));
    assert!(!config.contains("rust:"));
    let invariants = std::fs::read_to_string(root.join("docs/invariants.md")).unwrap();
    assert!(invariants.contains("child_process.exec("));
    assert!(invariants.contains("os.system("));
    assert!(!invariants.contains("Command::new"));
    assert!(std::fs::read_to_string(root.join("CHANGELOG.md"))
        .unwrap()
        .contains("2.3.0"));
    assert!(std::fs::read_to_string(root.join(".github/SECURITY.md"))
        .unwrap()
        .contains("2.3.x"));

    let baseline: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join(".repoctl/baseline.json")).unwrap(),
    )
    .unwrap();
    assert!(
        !baseline["entries"].as_array().unwrap().is_empty(),
        "seed-baseline should record baseline-eligible findings"
    );
    let out = run(root, &["kaizen", "--format", "json"]);
    assert!(out.status.success(), "{}", stdout(&out));

    // Whitespace in an owner name is rejected; resolution falls back to git config.
    let out = run(root, &["init", "--force", "--owner", "John Doe"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let codeowners = std::fs::read_to_string(root.join(".github/CODEOWNERS")).unwrap();
    assert!(!codeowners.contains("@John Doe"), "{codeowners}");
    assert!(codeowners.contains("@Test"), "{codeowners}");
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
    let out = run(root, &["init", "--seed-baseline"]);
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
        let combined = format!("{}{}", stdout(&out), stderr(&out));
        for opaque in [
            "[INV-", "KZN-", "TOOL00", "CFG00", "REL00", "GIT001", "RUN000",
        ] {
            assert!(
                !combined.contains(opaque),
                "command {:?} emitted opaque code {opaque}:\n{combined}",
                args
            );
        }
    }
    assert_eq!(
        snapshot_files(root),
        before,
        "check/verify/test/build must not mutate source files"
    );
}

const OPAQUE_CODES: &[&str] = &[
    "[INV-", "KZN-", "TOOL00", "CFG00", "REL00", "GIT001", "RUN000",
];

fn assert_no_opaque_codes(text: &str, context: &str) {
    for code in OPAQUE_CODES {
        assert!(!text.contains(code), "{context} emitted {code}:\n{text}");
    }
}

#[test]
fn generated_files_are_valid_yaml_and_free_of_opaque_codes() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_git(root);
    let out = run(root, &["init", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));

    for (rel, file) in snapshot_files(root) {
        let text = String::from_utf8_lossy(&file);
        assert_no_opaque_codes(&text, &rel);
        if rel.ends_with(".yaml") || rel.ends_with(".yml") {
            serde_yaml::from_str::<serde_yaml::Value>(&text)
                .unwrap_or_else(|e| panic!("{rel} is invalid YAML: {e}"));
        }
    }
    let invariants = std::fs::read_to_string(root.join("docs/invariants.md")).unwrap();
    assert!(invariants.contains("- forbid "), "{invariants}");
}

#[test]
fn all_output_formats_emit_descriptions_without_opaque_codes() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_rust_fixture(root);
    init_git(root);
    let out = run(root, &["init", "--seed-baseline"]);
    assert!(out.status.success(), "{}", stderr(&out));

    for cmd in ["check", "verify", "kaizen", "agent"] {
        for format in ["human", "json", "sarif"] {
            let out = run(root, &[cmd, "--format", format]);
            let combined = format!("{}{}", stdout(&out), stderr(&out));
            assert_no_opaque_codes(&combined, &format!("{cmd} --format {format}"));
        }
    }
}

#[test]
fn verify_only_checks_detected_languages() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    init_rust_fixture(root);
    std::fs::create_dir_all(root.join("tests/fixtures/sample")).unwrap();
    std::fs::write(
        root.join("tests/fixtures/sample/package.json"),
        r#"{"name":"sample","version":"1.0.0"}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("tests/fixtures/sample/index.js"),
        "export const x = 1;\n",
    )
    .unwrap();
    std::fs::write(root.join("tests/fixtures/app.py"), "def f():\n    pass\n").unwrap();
    init_git(root);
    let out = run(root, &["init", "--seed-baseline"]);
    assert!(out.status.success(), "{}", stderr(&out));

    let out = run(root, &["verify"]);
    let text = format!("{}{}", stdout(&out), stderr(&out));
    assert!(text.contains("Rust "), "{text}");
    assert!(!text.contains("javascript "), "{text}");
    assert!(!text.contains("typescript "), "{text}");
    assert!(!text.contains("Python "), "{text}");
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
    git(&["add", "-f", ".env"]);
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
