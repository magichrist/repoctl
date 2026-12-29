//! Declarative custom tasks from `docs/config.yaml`.

use repoctl::adapters;
use repoctl::config::schema::{Config, CustomTaskSpec};
use repoctl::model::{Requirement, TaskKind};

#[test]
fn custom_tasks_are_merged_with_adapter_tasks_and_honor_ordering() {
    let config = Config {
        tasks: vec![
            CustomTaskSpec {
                id: "docs-check".into(),
                label: "Docs check".into(),
                kind: "docs".into(),
                command: vec!["true".into()],
                cwd: Some("docs".into()),
                requirement: Requirement::Required,
                depends_on: vec!["custom:.:precheck".into()],
                ..Default::default()
            },
            CustomTaskSpec {
                id: "precheck".into(),
                label: String::new(),
                kind: "custom".into(),
                command: vec!["true".into()],
                ..Default::default()
            },
            CustomTaskSpec {
                id: "disabled-job".into(),
                kind: "custom".into(),
                command: vec!["false".into()],
                enabled: false,
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let tasks = adapters::tasks(
        &repoctl::model::Project {
            root: std::path::PathBuf::from("."),
            name: "empty".into(),
            languages: Vec::new(),
            packages: Vec::new(),
            workspaces: Vec::new(),
            files: Vec::new(),
            counts: Default::default(),
            excluded: Vec::new(),
        },
        &config,
    );

    let custom: Vec<_> = tasks
        .iter()
        .filter(|t| matches!(t.kind, TaskKind::Custom(_)))
        .collect();
    assert_eq!(custom.len(), 3);
    assert_eq!(custom[0].id, "docs-check");
    assert_eq!(custom[0].label, "Docs check");
    assert_eq!(custom[0].cwd.as_deref(), Some("docs"));
    assert_eq!(custom[0].depends_on, vec!["custom:.:precheck"]);
    assert_eq!(custom[1].id, "precheck");
    assert_eq!(custom[1].label, "Custom: precheck");
    assert!(custom[2].skipped_reason.is_some());
}
