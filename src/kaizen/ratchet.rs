//! Kaizen ratchet: baseline comparison, scoped exceptions, and gate decision.

use std::collections::BTreeSet;
use std::path::Path;

use crate::config::schema::{Config, Policies};
use crate::error::{Result, Severity};
use crate::model::{
    finding_matches_baseline_entry, Baseline, BaselineStatus, Finding, KaizenReport, Project,
    ScopedException,
};

use crate::kaizen::{baseline, registry};
use crate::policy::{self, is_expired, path_matches_glob};

/// Apply the baseline ratchet and scoped exceptions to collected findings.
pub fn apply(
    findings: Vec<Finding>,
    baseline: &Baseline,
    policies: &Policies,
    exceptions: &[ScopedException],
) -> KaizenReport {
    let all_exceptions: Vec<&ScopedException> = exceptions
        .iter()
        .chain(policies.exceptions.iter())
        .collect();

    let expired_exceptions = all_exceptions
        .iter()
        .filter(|exc| is_expired(exc.expires.as_deref()))
        .count();
    let mut evaluated: Vec<Finding> = findings
        .into_iter()
        .map(|mut f| {
            if f.exception.is_none() {
                if let Some(exc) = matching_exception(&f, &all_exceptions) {
                    f.exception = Some(exception_reason(exc));
                }
            }
            let rule = registry::rule(&f.rule_id);
            let always_fail = !f.baseline_eligible
                || f.severity == Severity::Critical
                || rule.is_some_and(|r| r.critical || !r.baseline_eligible);
            let baselined = baseline
                .entries
                .iter()
                .any(|e| finding_matches_baseline_entry(&f, e));
            f.baseline_status = if always_fail {
                BaselineStatus::AlwaysFail
            } else if baselined {
                BaselineStatus::Baseline
            } else {
                BaselineStatus::New
            };
            f
        })
        .collect();
    evaluated = policy::dedup_findings(evaluated);

    let fixed_violations = baseline
        .entries
        .iter()
        .filter(|e| {
            !evaluated
                .iter()
                .any(|f| finding_matches_baseline_entry(f, e))
        })
        .count();
    let baseline_count = evaluated
        .iter()
        .filter(|f| f.baseline_status == BaselineStatus::Baseline)
        .count();
    let new_violations = evaluated
        .iter()
        .filter(|f| f.baseline_status == BaselineStatus::New && f.exception.is_none())
        .count();

    // Critical/ineligible findings always fail by default (plan 06), but a
    // justified scoped exception with a named owner is the sanctioned escape
    // hatch; excepted findings are still reported, never silently dropped.
    let has_always_fail = evaluated
        .iter()
        .any(|f| f.baseline_status == BaselineStatus::AlwaysFail && f.exception.is_none());
    let strict_new = policies.kaizen.enabled
        && (policies.kaizen.reject_new_violations || !policies.kaizen.ratchet);
    let passed = !has_always_fail && !(strict_new && new_violations > 0);

    let mut rules_evaluated: BTreeSet<String> = registry::rules()
        .into_iter()
        .map(|r| r.id.to_string())
        .collect();
    for f in &evaluated {
        rules_evaluated.insert(f.rule_id.clone());
    }

    KaizenReport {
        findings: evaluated,
        baseline_count,
        new_violations,
        fixed_violations,
        stale_baseline_entries: fixed_violations,
        expired_exceptions,
        passed,
        rules_evaluated: rules_evaluated.into_iter().collect(),
    }
}

/// Load the baseline, collect findings, and evaluate the ratchet without mutating anything.
pub fn evaluate(
    root: &Path,
    project: &Project,
    config: &Config,
    policies: &Policies,
    changed: Option<&[String]>,
) -> Result<KaizenReport> {
    let baseline = baseline::load(root)?;
    let findings = collect_findings(root, project, config, policies, changed);
    let mut exceptions = config.exceptions.clone();
    exceptions.extend(policies.exceptions.clone());
    let mut report = apply(findings, &baseline, policies, &exceptions);
    if changed.is_some() {
        report.stale_baseline_entries = 0;
    }
    Ok(report)
}

/// Collect all policy findings for a project and annotate scoped exceptions.
pub fn collect_findings(
    root: &Path,
    project: &Project,
    config: &Config,
    policies: &Policies,
    changed: Option<&[String]>,
) -> Vec<Finding> {
    let mut findings = policy::collect(root, project, config, policies, changed);
    let exceptions: Vec<&ScopedException> = config
        .exceptions
        .iter()
        .chain(policies.exceptions.iter())
        .collect();
    for finding in &mut findings {
        if finding.exception.is_none() {
            if let Some(exc) = matching_exception(finding, &exceptions) {
                finding.exception = Some(exception_reason(exc));
            }
        }
    }
    policy::dedup_findings(findings)
}

fn matching_exception<'a>(
    finding: &Finding,
    exceptions: &[&'a ScopedException],
) -> Option<&'a ScopedException> {
    exceptions.iter().copied().find(|exc| {
        let rule_ok = exc.rule_id == "*" || exc.rule_id == finding.rule_id;
        rule_ok
            && !is_expired(exc.expires.as_deref())
            && path_matches_glob(&exc.path, &finding.path)
    })
}

fn exception_reason(exc: &ScopedException) -> String {
    let mut reason = format!("{} (owner: {})", exc.reason, exc.owner);
    if let Some(expires) = &exc.expires {
        reason.push_str(&format!(", expires: {expires}"));
    }
    reason
}
