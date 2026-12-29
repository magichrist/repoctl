use std::fs;
use std::path::Path;

use repoctl::config::load::{
    config_paths, load_baseline, load_config, load_policies, load_workflow, validate_config,
};
use repoctl::config::migrate::{check_version, migrate_yaml_map};
use repoctl::config::schema::{Config, LanguagesSetting, Policies};
use repoctl::error::ErrorClass;
use repoctl::model::{Baseline, Language};
use repoctl::RepoctlError;
use serde_yaml::Value;
use tempfile::TempDir;

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn read(root: &Path, rel: &str) -> String {
    fs::read_to_string(root.join(rel)).unwrap()
}

fn example_repoctl() -> TempDir {
    let dir = TempDir::new().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("repoctl_plan/examples/.repoctl");
    let target = dir.path().join(".repoctl");
    fs::create_dir_all(target.join("workflows")).unwrap();
    for entry in fs::read_dir(&source).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }
    fs::copy(
        source.join("workflows/default.yaml"),
        target.join("workflows/default.yaml"),
    )
    .unwrap();
    dir
}

#[test]
fn loads_example_files_and_built_in_defaults() {
    let dir = example_repoctl();
    let root = dir.path();

    let config = load_config(root).unwrap();
    assert_eq!(config.version, 1);
    assert_eq!(config.project.name.as_deref(), Some("example"));
    assert!(config.project.languages.is_auto());
    assert_eq!(config.detection.supported, Language::ALL.to_vec());
    assert!(config.paths.exclude.contains(&"node_modules".to_string()));

    let policies = load_policies(root).unwrap();
    assert_eq!(policies.version, 1);
    assert_eq!(policies.complexity.max_cyclomatic, 10);
    assert!(policies.git.conventional_commits);

    let workflow = load_workflow(root).unwrap().expect("workflow exists");
    assert_eq!(workflow.version, 1);
    assert!(workflow.workflows.contains_key("verify"));
    assert!(workflow.workflows["verify"]
        .tasks
        .contains(&"kaizen-strict".to_string()));

    let baseline = load_baseline(root).unwrap();
    assert_eq!(baseline.version, 1);
    assert!(baseline.entries.is_empty());

    assert_eq!(
        config_paths(root),
        vec![
            ".repoctl/baseline.json",
            ".repoctl/config.yaml",
            ".repoctl/policies.yaml",
            ".repoctl/workflows/default.yaml",
        ]
    );
    assert!(validate_config(root).is_empty());

    let empty = TempDir::new().unwrap();
    assert_eq!(load_config(empty.path()).unwrap(), Config::default());
    assert_eq!(load_policies(empty.path()).unwrap(), Policies::default());
    assert_eq!(load_baseline(empty.path()).unwrap(), Baseline::default());
    assert!(load_workflow(empty.path()).unwrap().is_none());
    assert!(validate_config(empty.path()).is_empty());
    assert!(config_paths(empty.path()).is_empty());
}

#[test]
fn rejects_future_and_unknown_versions_with_cfg001() {
    let dir = example_repoctl();
    let root = dir.path();
    write(
        root,
        ".repoctl/config.yaml",
        "version: 2\nproject:\n  name: example\n",
    );
    write(root, ".repoctl/policies.yaml", "version: 99\n");
    write(
        root,
        ".repoctl/workflows/default.yaml",
        "version: 3\nworkflows: {}\n",
    );
    write(
        root,
        ".repoctl/baseline.json",
        "{\"version\": 2, \"generated_by\": \"repoctl\", \"entries\": []}",
    );

    let before = read(root, ".repoctl/config.yaml");
    for err in [
        load_config(root).unwrap_err(),
        load_policies(root).unwrap_err(),
        load_workflow(root).unwrap_err(),
        load_baseline(root).unwrap_err(),
    ] {
        assert!(matches!(err, RepoctlError::Configuration(_)));
        assert_eq!(err.class(), ErrorClass::Configuration);
        assert!(err.to_string().contains("schema version"), "{err}");
    }

    let diagnostics = validate_config(root);
    let version_diags: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.message.contains("schema version"))
        .collect();
    assert_eq!(version_diags.len(), 4, "{diagnostics:?}");
    for path in [
        ".repoctl/config.yaml",
        ".repoctl/policies.yaml",
        ".repoctl/workflows/default.yaml",
        ".repoctl/baseline.json",
    ] {
        assert!(version_diags
            .iter()
            .any(|d| d.path.as_deref() == Some(path)));
    }
    assert_eq!(read(root, ".repoctl/config.yaml"), before);
    assert_eq!(config_paths(root).len(), 4);
}

#[test]
fn migrates_v0_yaml_in_memory_without_mutating_files() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let legacy_config = "\
version: 0
project_name: legacy-app
language: python
exclude_dirs: [generated, '*.tmp']
agents:
  enabled: false
";
    let legacy_policies = "\
version: 0
kaizen:
  ratchet: false
";
    write(root, ".repoctl/config.yaml", legacy_config);
    write(root, ".repoctl/policies.yaml", legacy_policies);

    let config = load_config(root).unwrap();
    assert_eq!(config.version, 1);
    assert_eq!(config.project.name.as_deref(), Some("legacy-app"));
    assert_eq!(
        config.project.languages,
        LanguagesSetting::Explicit(vec![Language::Python])
    );
    assert!(config.paths.exclude.contains(&"generated".to_string()));
    assert!(config.paths.exclude.contains(&"*.tmp".to_string()));
    assert!(config.paths.exclude.contains(&"node_modules".to_string()));
    assert!(!config.agents.enabled);
    assert!(config.detection.enabled);

    let policies = load_policies(root).unwrap();
    assert_eq!(policies.version, 1);
    assert!(!policies.kaizen.ratchet);
    assert!(policies.kaizen.enabled);

    // Files are untouched by migration.
    assert_eq!(read(root, ".repoctl/config.yaml"), legacy_config);
    assert_eq!(read(root, ".repoctl/policies.yaml"), legacy_policies);

    let value: Value = serde_yaml::from_str(legacy_config).unwrap();
    let (version, migrated) = migrate_yaml_map(0, &value).unwrap();
    assert_eq!(version, 1);
    assert_eq!(migrated["version"], 1);
    assert_eq!(migrated["project"]["languages"][0], "python");
    assert!(migrated["detection"]["enabled"].as_bool().unwrap());

    assert!(check_version(1, 1, ".repoctl/config.yaml").is_ok());
    let err = check_version(2, 1, ".repoctl/config.yaml").unwrap_err();
    assert!(err.to_string().contains("schema version"));
    assert!(migrate_yaml_map(2, &value).is_err());
    assert_eq!(migrate_yaml_map(1, &value).unwrap().0, 1);
}

#[test]
fn validates_syntax_unknown_fields_languages_patterns_workflows_and_baseline() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(
        root,
        ".repoctl/config.yaml",
        "\
version: 1
bogus_field: true
project:
  languages: [cobol]
detection:
  supported: [python, fortran]
paths:
  exclude: ['', '[unclosed']
",
    );
    write(
        root,
        ".repoctl/policies.yaml",
        "\
version: 1
git:
  prohibited_files: ['[bad']
unknown_section: {}
",
    );
    write(
        root,
        ".repoctl/workflows/default.yaml",
        "\
version: 1
extra: true
workflows:
  check:
    tasks: ['bad task!', format-check]
",
    );
    write(
        root,
        ".repoctl/baseline.json",
        r#"{
          "version": 1,
          "generated_by": "repoctl",
          "entries": [
            {
              "rule_id": "R001",
              "fingerprint": "not-a-hex-fingerprint",
              "path": "src/main.rs",
              "severity": "high",
              "message": "example",
              "first_seen": "2026-01-01"
            }
          ]
        }"#,
    );

    let before: Vec<_> = config_paths(root)
        .iter()
        .map(|p| (p.clone(), read(root, p)))
        .collect();

    assert!(load_config(root).is_err());
    let diagnostics = validate_config(root);
    let messages: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("unknown field 'bogus_field'")),
        "{diagnostics:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("invalid language name 'cobol'")),
        "{diagnostics:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("invalid language name 'fortran'")),
        "{diagnostics:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("invalid exclude pattern")),
        "{diagnostics:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("invalid fingerprint")),
        "{diagnostics:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("invalid workflow task name 'bad task!'")),
        "{diagnostics:?}"
    );
    assert!(diagnostics
        .iter()
        .all(|d| d.class == ErrorClass::Configuration));

    let after: Vec<_> = config_paths(root)
        .iter()
        .map(|p| (p.clone(), read(root, p)))
        .collect();
    assert_eq!(before, after, "validate_config must not mutate files");
}

#[test]
fn malformed_yaml_and_baseline_json_report_cfg002() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(
        root,
        ".repoctl/config.yaml",
        "version: 1\nproject: [unclosed\n",
    );
    write(root, ".repoctl/baseline.json", "{not valid json");

    assert!(load_config(root).is_err());
    assert!(load_baseline(root).is_err());
    let diagnostics = validate_config(root);
    assert_eq!(
        diagnostics
            .iter()
            .filter(|d| {
                d.message.contains("invalid baseline JSON") || d.message.contains("invalid YAML")
            })
            .map(|d| d.path.as_deref().unwrap())
            .collect::<Vec<_>>(),
        vec![".repoctl/baseline.json", ".repoctl/config.yaml"]
    );
}

#[test]
fn custom_tasks_load_and_validate_strictly() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(
        root,
        "docs/config.yaml",
        r#"version: 1
tasks:
  - id: docs-check
    label: Docs check
    kind: docs
    command: ["python3", "-m", "check_docs"]
    cwd: docs
    requirement: optional
    depends_on: ["precheck"]
    env:
      CI: "1"
    timeout_secs: 60
  - id: precheck
    command: ["true"]
"#,
    );
    assert!(
        validate_config(root).is_empty(),
        "{:?}",
        validate_config(root)
    );
    let config = load_config(root).unwrap();
    assert_eq!(config.tasks.len(), 2);
    assert_eq!(config.tasks[0].id, "docs-check");
    assert_eq!(config.tasks[0].command, vec!["python3", "-m", "check_docs"]);
    assert_eq!(config.tasks[0].cwd.as_deref(), Some("docs"));
    assert_eq!(config.tasks[0].depends_on, vec!["precheck"]);
    assert_eq!(config.tasks[0].env.get("CI").map(String::as_str), Some("1"));
    assert_eq!(config.tasks[0].timeout_secs, Some(60));

    write(
        root,
        "docs/config.yaml",
        r#"version: 1
tasks:
  - id: bad task!
    command: []
    cwd: ../escape
    requirement: bogus
    timeout_secs: 0
    unknown_field: true
  - id: bad_task
    command: []
    cwd: ../escape
    requirement: bogus
    timeout_secs: 0
    unknown_field: true
  - id: bad_task
    command: ["true"]
  - id: another_task
    command: ["sh", "-c", "echo hi"]
"#,
    );
    let diagnostics = validate_config(root);
    let messages: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert!(messages.iter().any(|m| m.contains("valid 'id'")));
    assert!(messages.iter().any(|m| m.contains("non-empty 'command'")));
    assert!(messages
        .iter()
        .any(|m| m.contains("escapes the project root") || m.contains("relative path inside")));
    assert!(messages
        .iter()
        .any(|m| m.contains("invalid custom task requirement")));
    assert!(messages.iter().any(|m| m.contains("positive integer")));
    assert!(messages
        .iter()
        .any(|m| m.contains("unknown field 'unknown_field'")));
    assert!(messages
        .iter()
        .any(|m| m.contains("duplicate custom task id")));
    assert!(load_config(root).is_err());
}

#[test]
fn exception_lifecycle_validates_owner_path_rule_and_expiry() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(
        root,
        "docs/policies.yaml",
        r#"version: 1
exceptions:
  - rule_id: KZN-SRC-002
    path: src/*.rs
    reason: legacy
    owner: alice
    expires: "2020-01-01"
  - rule_id: KZN-NOPE-999
    path: src/*.rs
    reason: typo
    owner: bob
  - rule_id: KZN-SRC-001
    path: src/*.rs
    reason: bad date
    owner: bob
    expires: "yesterday"
  - rule_id: KZN-SRC-001
    reason: missing path field
    owner: bob
  - rule_id: KZN-STR-001
    path: docs/*.md
    reason: dup one
    owner: bob
  - rule_id: KZN-STR-001
    path: docs/*.md
    reason: dup two
    owner: bob
"#,
    );
    let diagnostics = validate_config(root);
    let messages: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert!(messages.iter().any(|m| m.contains("expired on 2020-01-01")));
    assert!(diagnostics
        .iter()
        .any(|d| d.message.contains("expired on 2020-01-01")
            && d.severity == repoctl::error::Severity::Info
            && d.skipped));
    assert!(messages
        .iter()
        .any(|m| m.contains("unknown rule 'KZN-NOPE-999'")));
    assert!(messages
        .iter()
        .any(|m| m.contains("invalid exception expiry 'yesterday'")));
    assert!(messages
        .iter()
        .any(|m| m.contains("missing required field 'path'")));
    assert!(messages
        .iter()
        .any(|m| m.contains("duplicate exception for rule 'KZN-STR-001'")));
    assert!(load_policies(root).is_ok());
}
