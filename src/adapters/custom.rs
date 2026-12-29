//! User-defined tasks declared in `docs/config.yaml` (`tasks:`).
//!
//! These are converted into the same `Task` model as language adapters, so the
//! existing safe runner, dependency ordering, workflow ordering, and reporting
//! apply without any shell interpolation or special-case execution path.

use crate::config::schema::{Config, CustomTaskSpec};
use crate::model::{Task, TaskKind};

/// Build tasks from the declarative config, preserving declaration order.
pub fn tasks(config: &Config) -> Vec<Task> {
    config.tasks.iter().map(into_task).collect()
}

fn into_task(spec: &CustomTaskSpec) -> Task {
    let kind = TaskKind::Custom(spec.kind.clone());
    let label = if spec.label.trim().is_empty() {
        format!("Custom: {}", spec.id)
    } else {
        spec.label.clone()
    };
    let cwd = spec.cwd.clone().filter(|s| !s.is_empty());
    if !spec.enabled {
        return Task::skipped(
            spec.id.clone(),
            kind,
            label,
            spec.language,
            "Custom task disabled by configuration",
        );
    }
    let mut task = Task::new(
        spec.id.clone(),
        kind,
        label,
        spec.command.clone(),
        cwd,
        spec.requirement,
        spec.language,
        None,
    );
    task.depends_on = spec.depends_on.clone();
    task.env = spec.env.clone();
    if let Some(timeout) = spec.timeout_secs {
        task.timeout_secs = timeout;
    }
    task
}
