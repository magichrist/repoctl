//! `repoctl verify` — authoritative full verification gate.

use crate::commands::gates::shared::{category_task, remaining_kaizen_task, run_task_list};
use crate::commands::{finish_run, show_run, synthetic_result, Context};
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
    let report = build_verify_report(ctx)?;
    show_run(&report, format, verbose, quiet, no_color)
}

pub(crate) fn build_verify_report(ctx: &Context) -> Result<RunReport> {
    let config_diags = load::validate_config(&ctx.root);
    let config_ok = !config_diags
        .iter()
        .any(|d| d.class == ErrorClass::Configuration && d.severity != Severity::Info);
    let statuses = ctx.tool_statuses();
    let all_tasks = crate::adapters::tasks(&ctx.project, &ctx.config);
    let tool_diags = task_util::required_tool_failures(&statuses, &all_tasks);

    let mut results = run_task_list(ctx, "verify", all_tasks)?;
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
