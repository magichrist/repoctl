//! `repoctl check` — non-mutating format check, lint, type check, config validation.

use crate::commands::gates::shared::run_task_list;
use crate::commands::{finish_run, show_run, synthetic_result, Context};
use crate::config::load;
use crate::error::{ErrorClass, Result, Severity};
use crate::model::{OutputFormat, TaskKind};

pub fn check(
    ctx: &Context,
    format: OutputFormat,
    verbose: bool,
    quiet: bool,
    no_color: bool,
) -> Result<i32> {
    let config_diags = load::validate_config(&ctx.root);
    let config_ok = !config_diags
        .iter()
        .any(|d| d.class == ErrorClass::Configuration && d.severity != Severity::Info);
    let mut results = run_task_list(
        ctx,
        "check",
        crate::commands::select_tasks(
            &crate::adapters::tasks(&ctx.project, &ctx.config),
            &[TaskKind::FormatCheck, TaskKind::Lint, TaskKind::Typecheck],
        ),
    )?;
    results.push(synthetic_result(
        "config-validate",
        "config validation",
        TaskKind::ConfigValidate,
        config_ok,
        if config_ok {
            ".repoctl configuration valid".into()
        } else {
            "configuration errors detected".into()
        },
        config_diags.clone(),
    ));
    let report = finish_run("check", ctx, results, config_diags);
    show_run(&report, format, verbose, quiet, no_color)
}
