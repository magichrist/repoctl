//! Task graph helpers and run report construction.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use chrono::Utc;

use crate::error::{Diagnostic, ErrorClass, RepoctlError, Result, Severity};
use crate::model::{
    Requirement, RunReport, RunStatus, RunSummary, Task, TaskKind, TaskResult, Tool, ToolStatus,
};

/// Filter tasks by exact `TaskKind` equality while preserving input order.
pub fn filter_tasks(tasks: &[Task], kinds: &[TaskKind]) -> Vec<Task> {
    tasks
        .iter()
        .filter(|task| kinds.contains(&task.kind))
        .cloned()
        .collect()
}

/// Topologically order tasks by `depends_on` using a stable Kahn's algorithm.
///
/// Independent tasks keep their original relative order. Dependencies that do
/// not refer to a task in `tasks` are ignored (they may belong to a different
/// filtered subset). Cycles are rejected as configuration errors.
pub fn order_tasks(tasks: Vec<Task>) -> Result<Vec<Task>> {
    let n = tasks.len();
    if n == 0 {
        return Ok(tasks);
    }

    let mut index_by_id: HashMap<&str, usize> = HashMap::with_capacity(n);
    for (i, task) in tasks.iter().enumerate() {
        index_by_id.entry(task.id.as_str()).or_insert(i);
    }

    let mut dependencies: Vec<Vec<usize>> = Vec::with_capacity(n);
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, task) in tasks.iter().enumerate() {
        let mut seen = BTreeSet::new();
        let mut deps = Vec::new();
        for dep in &task.depends_on {
            if let Some(&j) = index_by_id.get(dep.as_str()) {
                // Self-dependencies are cycles and must be reported, not ignored.
                if seen.insert(j) {
                    deps.push(j);
                    dependents[j].push(i);
                }
            }
        }
        dependencies.push(deps);
    }

    let mut indegree: Vec<usize> = dependencies.iter().map(Vec::len).collect();
    let mut slots: Vec<Option<Task>> = tasks.into_iter().map(Some).collect();
    let mut ordered: Vec<Task> = Vec::with_capacity(n);
    let mut remaining: Vec<usize> = (0..n).collect();

    while !remaining.is_empty() {
        // Wave-based Kahn: all currently ready tasks keep their input order
        // before dependents unlocked by this wave are emitted.
        let ready: Vec<usize> = remaining
            .iter()
            .copied()
            .filter(|&i| indegree[i] == 0)
            .collect();
        if ready.is_empty() {
            let involved: Vec<&str> = remaining
                .iter()
                .map(|&i| slots[i].as_ref().map(|t| t.id.as_str()).unwrap_or(""))
                .collect();
            return Err(RepoctlError::Configuration(format!(
                "task dependency cycle detected among: {}",
                involved.join(", ")
            )));
        }
        let ready_set: BTreeSet<usize> = ready.iter().copied().collect();
        for &i in &ready {
            ordered.push(slots[i].take().expect("task slot not yet consumed"));
            for &dependent in &dependents[i] {
                indegree[dependent] -= 1;
            }
        }
        remaining.retain(|i| !ready_set.contains(i));
    }

    Ok(ordered)
}

/// Summarize task results into a deterministic `RunReport`.
pub fn build_run_report(
    command: &str,
    root: &Path,
    results: Vec<TaskResult>,
    diagnostics: Vec<Diagnostic>,
) -> RunReport {
    let mut summary = RunSummary::default();
    for result in &results {
        match result.status {
            crate::model::TaskStatus::Passed => summary.passed += 1,
            crate::model::TaskStatus::Failed => summary.failed += 1,
            crate::model::TaskStatus::Skipped => summary.skipped += 1,
            crate::model::TaskStatus::Cancelled => summary.cancelled += 1,
        }
    }

    let status = if summary.failed > 0 {
        RunStatus::Failed
    } else if summary.cancelled > 0 {
        RunStatus::Cancelled
    } else if summary.skipped > 0 {
        RunStatus::Partial
    } else {
        RunStatus::Passed
    };

    let duration_ms = results
        .iter()
        .map(|r| r.duration_ms)
        .fold(0u64, u64::saturating_add);

    RunReport {
        command: command.to_string(),
        project_root: root.display().to_string().replace('\\', "/"),
        started_at: Utc::now().to_rfc3339(),
        duration_ms,
        status,
        tasks: results,
        diagnostics,
        summary,
    }
}

/// Produce deduplicated `TOOL001` diagnostics for required tools whose status
/// reports the executable as unavailable.
pub fn required_tool_failures(statuses: &[ToolStatus], tasks: &[Task]) -> Vec<Diagnostic> {
    fn matching_status<'a>(statuses: &'a [ToolStatus], tool: &Tool) -> Option<&'a ToolStatus> {
        statuses
            .iter()
            .find(|s| s.name == tool.name && s.command == tool.command)
            .or_else(|| statuses.iter().find(|s| s.name == tool.name))
            .or_else(|| statuses.iter().find(|s| s.command == tool.command))
    }

    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut diagnostics = Vec::new();

    for task in tasks {
        if task.requirement == Requirement::Unavailable {
            continue;
        }
        let Some(tool) = task.tool.as_ref() else {
            continue;
        };
        let required =
            task.requirement == Requirement::Required || tool.requirement == Requirement::Required;
        if !required || !seen.insert(tool.name.clone()) {
            continue;
        }
        let Some(status) = matching_status(statuses, tool).filter(|s| !s.available) else {
            continue;
        };

        let hint = status
            .install_hint
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .or_else(|| {
                if tool.install_hint.trim().is_empty() {
                    None
                } else {
                    Some(tool.install_hint.clone())
                }
            })
            .unwrap_or_else(|| {
                format!(
                    "Install '{}' and ensure it is available on PATH.",
                    tool.command
                )
            });

        diagnostics.push(Diagnostic {
            id: "TOOL001".to_string(),
            class: ErrorClass::MissingTool,
            severity: Severity::Critical,
            message: format!(
                "Required tool '{}' (command '{}') is not available",
                tool.name, tool.command
            ),
            path: None,
            line: None,
            rule_id: None,
            rationale: None,
            remediation: Some(hint),
            baseline_status: None,
            skipped: false,
            tool: Some(tool.name.clone()),
        });
    }

    diagnostics
}
