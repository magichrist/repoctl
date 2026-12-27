use std::collections::HashSet;

use repoctl::config::schema::Config;
use repoctl::model::Language;

use crate::common::{fixture, package, project};

#[test]
fn mixed_repo_emits_unique_deterministic_ids_for_all_four_languages() {
    let root = fixture("typescript");
    let project = project(
        root,
        &[
            Language::Python,
            Language::JavaScript,
            Language::TypeScript,
            Language::Rust,
        ],
        vec![
            package(".", Language::Python),
            package("web", Language::JavaScript),
            package("app", Language::TypeScript),
            package("native", Language::Rust),
        ],
    );
    let config = Config::default();

    let tasks = repoctl::adapters::tasks(&project, &config);
    let tools = repoctl::adapters::tools(&project, &config);
    assert!(!tasks.is_empty());
    assert!(!tools.is_empty());

    let unique: HashSet<(&str, Option<&str>)> = tasks
        .iter()
        .map(|t| (t.id.as_str(), t.cwd.as_deref()))
        .collect();
    assert_eq!(unique.len(), tasks.len(), "duplicate (id, cwd) in tasks");
    assert_eq!(repoctl::adapters::tasks(&project, &config), tasks);

    for language in Language::ALL {
        assert!(
            tasks.iter().any(|t| t.language == Some(language)),
            "missing tasks for {language}"
        );
        assert!(
            tools.iter().any(|t| t.language == Some(language)),
            "missing tools for {language}"
        );
    }

    // Format checks are always non-mutating.
    for task in tasks
        .iter()
        .filter(|t| t.kind == repoctl::model::TaskKind::FormatCheck)
    {
        let argv = task.command.as_ref().expect("format check has command");
        assert!(
            argv.iter().any(|a| a == "--check" || a == "format"),
            "format check lacks check mode: {argv:?}"
        );
        assert!(!argv.iter().any(|a| a == "--write" || a == "-w"));
    }
}
