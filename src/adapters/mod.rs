//! Language adapters. Each module exposes `tools()` and `tasks()` with the
//! same signature so the dispatcher can compose a plan for mixed repositories.

pub mod javascript;
pub mod python;
pub mod rust;
pub mod typescript;

use crate::config::schema::Config;
use crate::model::{Language, Project, Task, Tool, ToolStatus};

/// Return the configured tools for all detected languages, including optional
/// security scanners.
pub fn tools(project: &Project, config: &Config) -> Vec<Tool> {
    let mut all = Vec::new();
    for language in project.detected_languages() {
        let mut lang_tools = match language {
            Language::Python => python::tools(project, config),
            Language::JavaScript => javascript::tools(project, config),
            Language::TypeScript => typescript::tools(project, config),
            Language::Rust => rust::tools(project, config),
        };
        all.append(&mut lang_tools);
    }
    all
}

/// Build one task per available adapter capability for detected languages.
pub fn tasks(project: &Project, config: &Config) -> Vec<Task> {
    let mut all = Vec::new();
    for language in project.detected_languages() {
        let mut lang_tasks = match language {
            Language::Python => python::tasks(project, config),
            Language::JavaScript => javascript::tasks(project, config),
            Language::TypeScript => typescript::tasks(project, config),
            Language::Rust => rust::tasks(project, config),
        };
        all.append(&mut lang_tasks);
    }
    dedup_tasks(all)
}

/// Resolve tool availability and version information without executing project
/// scripts (only `--version` probes).
pub fn tool_statuses(project: &Project, config: &Config) -> Vec<ToolStatus> {
    let mut statuses = Vec::new();
    for tool in tools(project, config) {
        let resolved = which::which(&tool.command).ok();
        let version = resolved.as_ref().and_then(|path| {
            let default_args = ["--version".to_string()];
            let args = tool.version_args.as_deref().unwrap_or(&default_args);
            let output = std::process::Command::new(path).args(args).output().ok()?;
            let text = if output.status.success() {
                String::from_utf8_lossy(&output.stdout)
            } else {
                String::from_utf8_lossy(&output.stderr)
            };
            Some(
                text.lines()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or("")
                    .trim()
                    .to_string(),
            )
            .filter(|s| !s.is_empty())
        });
        statuses.push(ToolStatus {
            name: tool.name.clone(),
            command: tool.command.clone(),
            version,
            available: resolved.is_some(),
            required: tool.requirement == crate::model::Requirement::Required,
            purpose: tool.purpose.clone(),
            install_hint: Some(tool.install_hint.clone()),
        });
    }
    statuses.sort_by(|a, b| (&a.name, &a.command).cmp(&(&b.name, &b.command)));
    statuses.dedup_by(|a, b| a.name == b.name && a.command == b.command);
    statuses
}

fn dedup_tasks(tasks: Vec<Task>) -> Vec<Task> {
    let mut seen = std::collections::HashSet::new();
    tasks
        .into_iter()
        .filter(|t| seen.insert((t.id.clone(), t.cwd.clone())))
        .collect()
}
