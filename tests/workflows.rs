//! Validate the repository's own GitHub Actions workflows.

use std::path::Path;

fn workflow(name: &str) -> (String, serde_yaml::Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".github/workflows")
        .join(name);
    let text = std::fs::read_to_string(path).unwrap();
    let yaml = serde_yaml::from_str(&text).unwrap();
    (text, yaml)
}

#[test]
fn ci_pins_toolchain_uses_cargo_checks_and_bounds_all_jobs() {
    let (text, yaml) = workflow("ci.yml");
    assert!(
        yaml["concurrency"]["cancel-in-progress"].as_bool() == Some(true),
        "CI must cancel superseded runs"
    );

    let toolchains: Vec<&str> = yaml["jobs"]
        .as_mapping()
        .unwrap()
        .iter()
        .flat_map(|(name, job)| {
            assert!(
                job.get("timeout-minutes").is_some(),
                "job {name:?} needs an explicit timeout"
            );
            job["steps"]
                .as_sequence()
                .unwrap()
                .iter()
                .filter_map(|step| step["uses"].as_str())
                .filter(|uses| uses.starts_with("dtolnay/rust-toolchain@"))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(toolchains.len(), 2, "every job must install Rust");
    for uses in &toolchains {
        assert!(!uses.ends_with("@stable"), "pin the Rust toolchain: {uses}");
        assert_eq!(*uses, toolchains[0], "all jobs must share one toolchain");
    }

    let matrix = &yaml["jobs"]["cross-platform"]["strategy"]["matrix"]["os"];
    assert_eq!(
        matrix.as_sequence().unwrap(),
        &[
            serde_yaml::Value::String("ubuntu-latest".into()),
            serde_yaml::Value::String("macos-latest".into()),
        ]
    );
    assert_eq!(
        yaml["jobs"]["cross-platform"]["if"].as_str(),
        Some("github.event_name != 'push'")
    );
    assert!(
        !text.contains("./target/release/repoctl"),
        "CI must not invoke the repoctl binary"
    );
    let commands: Vec<&str> = yaml["jobs"]
        .as_mapping()
        .unwrap()
        .values()
        .flat_map(|job| job["steps"].as_sequence().unwrap())
        .filter_map(|step| step["run"].as_str())
        .collect();
    for cmd in &commands {
        assert!(
            cmd.starts_with("cargo fmt ")
                || cmd.starts_with("cargo clippy ")
                || cmd.starts_with("cargo test ")
                || cmd.starts_with("cargo build "),
            "unexpected CI check command: {cmd}"
        );
    }
}

#[test]
fn release_builds_linux_and_arm64_and_documents_commits() {
    let (_, yaml) = workflow("release.yml");
    assert_eq!(yaml["on"]["push"]["tags"][0].as_str(), Some("v*"));
    assert_eq!(yaml["permissions"]["contents"].as_str(), Some("write"));
    for (name, job) in yaml["jobs"].as_mapping().unwrap() {
        assert!(
            job.get("timeout-minutes").is_some(),
            "job {name:?} needs an explicit timeout"
        );
    }

    let targets: Vec<&str> = yaml["jobs"]["build"]["strategy"]["matrix"]["include"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|entry| entry["target"].as_str().unwrap())
        .collect();
    assert_eq!(
        targets,
        vec![
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
            "aarch64-apple-darwin"
        ]
    );
    let scripts: Vec<&str> = yaml["jobs"]
        .as_mapping()
        .unwrap()
        .values()
        .flat_map(|job| job["steps"].as_sequence().unwrap())
        .filter_map(|step| step["run"].as_str())
        .collect();
    assert!(
        scripts.iter().any(|s| s.contains("cargo build --release")),
        "release must build the binary"
    );
    assert!(
        scripts.iter().any(|s| s.contains("gh release create")),
        "release must publish a GitHub Release"
    );
    assert!(
        scripts
            .iter()
            .any(|s| s.contains("git log") && s.contains("CHANGELOG.md")),
        "release notes must list commits and changelog entries"
    );
}

#[test]
fn ci_template_installs_repoctl_from_release_assets() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates/ci/repoctl.yml");
    let text = std::fs::read_to_string(path).unwrap();
    let yaml: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    assert_eq!(yaml["name"], "repoctl");
    assert_eq!(
        text.matches("gh release download --repo magichrist/repoctl")
            .count(),
        3
    );
    assert!(!text.contains("cargo install repoctl --locked"));
}
