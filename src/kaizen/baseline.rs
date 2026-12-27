//! Baseline persistence, refresh, and diffing.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use crate::config::load::BASELINE_FILE;
use crate::error::{RepoctlError, Result};
pub use crate::model::Baseline;
use crate::model::{BaselineEntry, Finding};

pub struct BaselineDiff {
    pub new: Vec<Finding>,
    pub fixed: Vec<BaselineEntry>,
    pub retained: usize,
}

/// Load `.repoctl/baseline.json`; a missing file yields an empty v1 baseline.
/// Malformed or unsupported files fail with `CFG002`.
pub fn load(root: &Path) -> Result<Baseline> {
    let path = root.join(BASELINE_FILE);
    if !path.is_file() {
        return Ok(Baseline::default());
    }
    let text = fs::read_to_string(&path)?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
        RepoctlError::Configuration(format!("CFG002: {BASELINE_FILE}: invalid JSON: {e}"))
    })?;
    // Versionless/v0 baselines are migrated in memory (never silently rewritten).
    let version = value.get("version").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
    });
    let mut baseline: Baseline = if version.unwrap_or(0) == 0 {
        migrate_v0(&value)?
    } else {
        serde_json::from_value(value).map_err(|e| {
            RepoctlError::Configuration(format!("CFG002: {BASELINE_FILE}: invalid schema: {e}"))
        })?
    };
    if baseline.version != 1 {
        return Err(RepoctlError::Configuration(format!(
            "CFG002: {BASELINE_FILE}: unsupported baseline version {}; expected 1",
            baseline.version
        )));
    }
    if baseline.entries.iter().any(|e| {
        e.rule_id.trim().is_empty()
            || e.fingerprint.trim().is_empty()
            || e.path.trim().is_empty()
            || e.first_seen.trim().is_empty()
    }) {
        return Err(RepoctlError::Configuration(format!(
            "CFG002: {BASELINE_FILE}: baseline entry is missing required fields"
        )));
    }
    sort_entries(&mut baseline.entries);
    Ok(baseline)
}

/// Migrate a v0/versionless baseline (bare entry array or `{ "entries": [...] }`)
/// into the v1 schema in memory. Explicit `baseline --refresh` writes the result.
fn migrate_v0(value: &serde_json::Value) -> Result<Baseline> {
    let entries_value = value
        .get("entries")
        .cloned()
        .unwrap_or_else(|| value.clone());
    let raw = entries_value.as_array().ok_or_else(|| {
        RepoctlError::Configuration(format!(
            "CFG002: {BASELINE_FILE}: v0 baseline must be an array of entries or an object with 'entries'"
        ))
    })?;
    let mut entries = Vec::with_capacity(raw.len());
    for item in raw {
        let obj = item.as_object().ok_or_else(|| {
            RepoctlError::Configuration(format!("CFG002: {BASELINE_FILE}: invalid v0 entry"))
        })?;
        let str_field = |key: &str| -> String {
            obj.get(key)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        };
        let rule_id = str_field("rule_id");
        let path = str_field("path");
        let message = str_field("message");
        entries.push(BaselineEntry {
            fingerprint: if obj.get("fingerprint").and_then(|v| v.as_str()).is_some() {
                str_field("fingerprint")
            } else {
                crate::model::make_fingerprint(&rule_id, &path, &message)
            },
            rule_id,
            path,
            severity: obj
                .get("severity")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or(crate::error::Severity::Medium),
            message,
            first_seen: if str_field("first_seen").is_empty() {
                "unknown".to_string()
            } else {
                str_field("first_seen")
            },
        });
    }
    Ok(Baseline {
        version: 1,
        generated_by: "repoctl".to_string(),
        entries,
    })
}

/// Write a deterministic, pretty-printed v1 baseline.
pub fn save(root: &Path, baseline: &Baseline) -> Result<()> {
    let path = root.join(BASELINE_FILE);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut normalized = baseline.clone();
    normalized.version = 1;
    normalized.generated_by = "repoctl".to_string();
    sort_entries(&mut normalized.entries);
    let text = crate::model::to_pretty_json(&normalized)?;
    fs::write(path, format!("{text}\n"))?;
    Ok(())
}

/// Rebuild a baseline from current findings while preserving `first_seen` dates.
///
/// This is a pure operation: callers explicitly invoke `save` to persist it.
/// Critical or baseline-ineligible findings are never stored.
pub fn refresh(root: &Path, findings: &[Finding]) -> Result<Baseline> {
    let old = load(root)?;
    let first_seen: HashMap<&str, &str> = old
        .entries
        .iter()
        .map(|e| (e.fingerprint.as_str(), e.first_seen.as_str()))
        .collect();
    let today = crate::policy::today_utc();
    let mut entries = Vec::new();
    for finding in findings {
        if !finding.baseline_eligible || finding.severity == crate::error::Severity::Critical {
            continue;
        }
        if let Some(rule) = crate::kaizen::registry::rule(&finding.rule_id) {
            if !rule.baseline_eligible || rule.critical {
                continue;
            }
        }
        entries.push(BaselineEntry {
            rule_id: finding.rule_id.clone(),
            fingerprint: finding.fingerprint.clone(),
            path: crate::policy::normalize_rel(&finding.path),
            severity: finding.severity,
            message: finding.message.clone(),
            first_seen: first_seen
                .get(finding.fingerprint.as_str())
                .copied()
                .unwrap_or(today.as_str())
                .to_string(),
        });
    }
    sort_entries(&mut entries);
    Ok(Baseline {
        version: 1,
        generated_by: "repoctl".to_string(),
        entries,
    })
}

/// Classify current findings against an existing baseline.
pub fn diff(old: &Baseline, current: &[Finding]) -> BaselineDiff {
    let old_fps: HashSet<&str> = old.entries.iter().map(|e| e.fingerprint.as_str()).collect();
    let current_fps: HashSet<&str> = current.iter().map(|f| f.fingerprint.as_str()).collect();
    let new: Vec<Finding> = current
        .iter()
        .filter(|f| !old_fps.contains(f.fingerprint.as_str()))
        .cloned()
        .collect();
    let retained = current
        .iter()
        .filter(|f| old_fps.contains(f.fingerprint.as_str()))
        .map(|f| f.fingerprint.as_str())
        .collect::<HashSet<_>>()
        .len();
    let mut fixed: Vec<BaselineEntry> = old
        .entries
        .iter()
        .filter(|e| !current_fps.contains(e.fingerprint.as_str()))
        .cloned()
        .collect();
    fixed.sort_by(|a, b| (&a.rule_id, &a.fingerprint).cmp(&(&b.rule_id, &b.fingerprint)));
    BaselineDiff {
        new,
        fixed,
        retained,
    }
}

fn sort_entries(entries: &mut Vec<BaselineEntry>) {
    entries.sort_by(|a, b| {
        (&a.rule_id, &a.fingerprint, &a.path, &a.message).cmp(&(
            &b.rule_id,
            &b.fingerprint,
            &b.path,
            &b.message,
        ))
    });
    let mut seen = HashSet::new();
    entries.retain(|e| seen.insert(e.fingerprint.clone()));
}
