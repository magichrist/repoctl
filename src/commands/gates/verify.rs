//! `repoctl verify` — authoritative full verification gate.

use crate::commands::gates::shared::{
    category_task, remaining_kaizen_task, run_task_list, run_task_list_streaming,
};
use crate::commands::{emit, finish_run, show_run, show_run_compact, synthetic_result, Context};
use crate::config::load;
use crate::error::{Diagnostic, ErrorClass, Result, Severity};
use crate::execution::task as task_util;
use crate::kaizen::ratchet;
use crate::model::{OutputFormat, RunReport, TaskKind, TaskResult};

pub fn verify(
    ctx: &Context,
    format: OutputFormat,
    verbose: bool,
    quiet: bool,
    no_color: bool,
) -> Result<i32> {
    let stream = format == OutputFormat::Human;
    let report = build_verify_report(ctx, stream, quiet)?;
    if stream {
        show_run_compact(&report, format, verbose, quiet, no_color)
    } else {
        show_run(&report, format, verbose, quiet, no_color)
    }
}

pub(crate) fn build_verify_report(ctx: &Context, stream: bool, quiet: bool) -> Result<RunReport> {
    let config_diags = load::validate_config(&ctx.root);
    let config_ok = !config_diags
        .iter()
        .any(|d| d.class == ErrorClass::Configuration && d.severity != Severity::Info);
    let statuses = ctx.tool_statuses();
    let all_tasks = crate::adapters::tasks(&ctx.project, &ctx.config);
    let tool_diags = task_util::required_tool_failures(&statuses, &all_tasks);

    let mut results = run_adapter_tasks(ctx, all_tasks, stream, quiet)?;
    results.push(synthetic_result(
        "config-validation",
        "config and toolchain validation",
        TaskKind::ConfigValidate,
        config_ok && tool_diags.is_empty(),
        if config_ok && tool_diags.is_empty() {
            "configuration and required tools valid".into()
        } else {
            "configuration or required toolchain invalid".into()
        },
        config_diags.clone(),
    ));

    let kreport = ratchet::evaluate(&ctx.root, &ctx.project, &ctx.config, &ctx.policies, None)?;
    results.extend(policy_tasks(&kreport));

    let mut extra: Vec<Diagnostic> = config_diags;
    extra.extend(tool_diags);
    Ok(finish_run("verify", ctx, results, extra))
}

fn run_adapter_tasks(
    ctx: &Context,
    tasks: Vec<crate::model::Task>,
    stream: bool,
    quiet: bool,
) -> Result<Vec<TaskResult>> {
    if !stream {
        return run_task_list(ctx, "verify", tasks);
    }
    run_task_list_streaming(ctx, "verify", tasks, |result| {
        if quiet && result.status == crate::model::TaskStatus::Skipped {
            return;
        }
        let marker = match result.status {
            crate::model::TaskStatus::Passed => "[PASS]",
            crate::model::TaskStatus::Failed | crate::model::TaskStatus::Cancelled => "[FAIL]",
            crate::model::TaskStatus::Skipped => "[SKIP]",
        };
        emit(
            format!("{marker} {}", crate::report::compact_label(&result.label)),
            false,
        );
    })
}

fn policy_tasks(kreport: &crate::model::KaizenReport) -> Vec<TaskResult> {
    use crate::model::RuleCategory;
    let mut out = Vec::new();

    let groups: [(&str, &str, TaskKind, &[RuleCategory]); 3] = [
        (
            "architecture",
            "architecture and ownership",
            TaskKind::Architecture,
            &[RuleCategory::Architecture],
        ),
        (
            "documentation",
            "documentation consistency",
            TaskKind::Documentation,
            &[RuleCategory::Documentation],
        ),
        (
            "security",
            "security and hygiene",
            TaskKind::SecurityAudit,
            &[RuleCategory::Security, RuleCategory::Git],
        ),
    ];
    let mut covered: Vec<String> = Vec::new();
    for (id, label, kind, categories) in groups {
        if let Some(result) = category_task(kreport, id, label, kind, categories, &mut covered) {
            out.push(result);
        }
    }

    out.push(crate::commands::kaizen_task(
        "kaizen-strict",
        "strict Kaizen ratchet",
        kreport,
        true,
    ));
    out.push(remaining_kaizen_task(kreport, &covered));
    out
}
