//! Schema version checks and in-memory migration of legacy `.repoctl` YAML files.
//!
//! Migration never writes to disk: callers load a YAML mapping, migrate it in
//! memory, and deserialize the result into the v1 schema.

use serde_yaml::{Mapping, Value};

use crate::config::schema::{default_excludes, Config, Policies};
use crate::error::{RepoctlError, Result};

const POLICY_KEYS: &[&str] = &[
    "architecture",
    "invariants",
    "complexity",
    "git",
    "documentation",
    "security",
    "kaizen",
];

/// Reject any schema version other than the expected one with a stable
/// `CFG001` diagnostic identifier.
pub fn check_version(version: u32, expected: u32, file: &str) -> Result<()> {
    if version != expected {
        return Err(RepoctlError::Configuration(format!(
            "CFG001: unsupported {file} schema version {version}; expected {expected}"
        )));
    }
    Ok(())
}

/// Migrate a v0 YAML mapping to v1 without touching the filesystem.
///
/// * Fills missing default keys for the detected schema (config or policies).
/// * Renames legacy keys: `exclude_dirs` -> `paths.exclude`,
///   `language`/`languages` -> `project.languages`, `project_name` ->
///   `project.name`.
/// * Rejects versions greater than 1.
pub fn migrate_yaml_map(version: u32, value: &Value) -> Result<(u32, Value)> {
    match version {
        1 => Ok((1, value.clone())),
        0 => migrate_v0(value),
        other => Err(RepoctlError::Configuration(format!(
            "CFG001: unsupported configuration schema version {other}; expected 1"
        ))),
    }
}

fn migrate_v0(value: &Value) -> Result<(u32, Value)> {
    let Some(original) = value.as_mapping() else {
        return Err(RepoctlError::Configuration(
            "CFG002: expected a YAML mapping at the document root".to_string(),
        ));
    };

    let is_policies = POLICY_KEYS
        .iter()
        .any(|key| map_get(original, key).is_some());
    let defaults = if is_policies {
        serde_yaml::to_value(Policies::default())
    } else {
        serde_yaml::to_value(Config::default())
    }
    .map_err(|e| RepoctlError::Configuration(format!("CFG002: default schema: {e}")))?;
    let Some(default_map) = defaults.as_mapping() else {
        return Err(RepoctlError::Internal(
            "default schema is not a YAML mapping".to_string(),
        ));
    };

    let mut migrated = original.clone();
    let legacy_language =
        map_remove(&mut migrated, "language").or_else(|| map_remove(&mut migrated, "languages"));
    let legacy_excludes =
        map_remove(&mut migrated, "exclude_dirs").or_else(|| map_remove(&mut migrated, "exclude"));
    let legacy_name = map_remove(&mut migrated, "project_name");

    if let Some(language) = legacy_language {
        let project = ensure_section(&mut migrated, "project");
        if map_get(project, "languages").is_none() {
            map_insert(project, "languages", normalize_languages(language));
        }
    }
    if let Some(name) = legacy_name {
        let project = ensure_section(&mut migrated, "project");
        if map_get(project, "name").is_none() {
            map_insert(project, "name", name);
        }
    }
    if let Some(excludes) = legacy_excludes {
        let paths = ensure_section(&mut migrated, "paths");
        let mut combined = default_excludes();
        extend_excludes(&mut combined, &excludes);
        if let Some(existing) = map_get(paths, "exclude") {
            extend_excludes(&mut combined, existing);
        }
        map_insert(
            paths,
            "exclude",
            Value::Sequence(combined.into_iter().map(Value::String).collect()),
        );
    }

    let mut base = default_map.clone();
    merge_maps(&mut base, &migrated);
    map_insert(&mut base, "version", Value::Number(1.into()));
    Ok((1, Value::Mapping(base)))
}

fn normalize_languages(value: Value) -> Value {
    match value {
        Value::String(s) if s.trim().eq_ignore_ascii_case("auto") => Value::String("auto".into()),
        Value::String(s) => Value::Sequence(vec![Value::String(s)]),
        other => other,
    }
}

fn extend_excludes(existing: &mut Vec<String>, value: &Value) {
    match value {
        Value::Sequence(items) => {
            for item in items {
                if let Some(text) = item.as_str() {
                    let cleaned = text.trim().trim_end_matches('/').to_string();
                    if !cleaned.is_empty() && !existing.contains(&cleaned) {
                        existing.push(cleaned);
                    }
                }
            }
        }
        Value::String(text) => {
            let cleaned = text.trim().trim_end_matches('/').to_string();
            if !cleaned.is_empty() && !existing.contains(&cleaned) {
                existing.push(cleaned);
            }
        }
        _ => {}
    }
}

fn ensure_section<'a>(root: &'a mut Mapping, key: &str) -> &'a mut Mapping {
    let value = root
        .entry(Value::String(key.to_string()))
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    if !value.is_mapping() {
        *value = Value::Mapping(Mapping::new());
    }
    value.as_mapping_mut().expect("mapping was just ensured")
}

fn merge_maps(base: &mut Mapping, overlay: &Mapping) {
    for (key, value) in overlay {
        if let Some(Value::Mapping(base_map)) = base.get_mut(key) {
            if let Some(overlay_map) = value.as_mapping() {
                merge_maps(base_map, overlay_map);
                continue;
            }
        }
        base.insert(key.clone(), value.clone());
    }
}

pub(crate) fn map_get<'a>(map: &'a Mapping, key: &str) -> Option<&'a Value> {
    map.get(Value::String(key.to_string()))
}

pub(crate) fn map_remove(map: &mut Mapping, key: &str) -> Option<Value> {
    map.remove(Value::String(key.to_string()))
}

pub(crate) fn map_insert(map: &mut Mapping, key: &str, value: Value) {
    map.insert(Value::String(key.to_string()), value);
}
