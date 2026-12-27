//! Fixture-matrix end-to-end tests for `repoctl detect` / `inspect`.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_repoctl")
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .arg("--root")
        .arg(root)
        .args(args)
        .output()
        .expect("failed to launch repoctl")
}

fn detect(name: &str) -> Value {
    let root = fixture(name);
    let out = run(&root, &["detect", "--format", "json"]);
    assert!(
        out.status.success(),
        "detect failed for {name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn languages(project: &Value) -> Vec<&str> {
    project["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["language"].as_str().unwrap())
        .collect()
}

#[test]
fn single_language_fixtures() {
    for (name, expected) in [
        ("python_simple", "python"),
        ("javascript_simple", "javascript"),
        ("typescript_simple", "typescript"),
        ("rust_simple", "rust"),
    ] {
        let project = detect(name);
        assert!(languages(&project).contains(&expected), "{name}: {project}");
    }
}

#[test]
fn mixed_language_fixtures() {
    let js_ts = detect("mixed_js_ts");
    assert!(languages(&js_ts).contains(&"javascript"));
    assert!(languages(&js_ts).contains(&"typescript"));

    let py_rs = detect("mixed_python_rust");
    assert!(languages(&py_rs).contains(&"python"));
    assert!(languages(&py_rs).contains(&"rust"));
}

#[test]
fn monorepo_fixture_detects_workspaces_and_packages() {
    let project = detect("monorepo_cargo_npm");
    assert!(project["workspaces"].as_array().unwrap().len() >= 2);
    // The repo root is a private workspace root (no [package], "private": true) and is
    // intentionally skipped as a package; only the leaf packages (core, web) are reported.
    assert!(project["packages"].as_array().unwrap().len() >= 2);
    let names: Vec<&str> = project["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert!(names.contains(&"core"), "packages: {names:?}");
    assert!(names.contains(&"web"), "packages: {names:?}");
}

#[test]
fn generated_vendor_and_ignored_dirs_are_classified() {
    let project = detect("generated_vendor");
    let classes: Vec<(&str, &str)> = project["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["path"].as_str().unwrap(), f["class"].as_str().unwrap()))
        .collect();
    assert!(classes.iter().any(|(p, _)| *p == "src/app.py"));
    assert!(classes
        .iter()
        .any(|(p, c)| *p == "src/app.generated.py" && *c == "generated"));
    assert!(classes
        .iter()
        .any(|(p, c)| *p == "vendor/lib.py" && *c == "vendored"));
    assert!(
        !classes.iter().any(|(p, _)| p.starts_with("dist/")),
        "ignored build output should be excluded"
    );
}

#[test]
fn unsupported_config_version_is_rejected() {
    let out = run(
        &fixture("malformed_config"),
        &["detect", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("version") || stderr.contains("CFG001"),
        "{stderr}"
    );
}
