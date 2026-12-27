//! Architecture policy checks: ownership boundaries, forbidden imports, and cycles.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use regex::Regex;
use serde_yaml::Value;

use crate::config::schema::{Config, Policies};
use crate::model::{FileClass, Finding, Language, Project};

use super::{
    dedup_findings, extension_of, infer_file_class, normalize_rel, path_matches_glob, read_text,
    rule_finding, walk_files,
};

#[derive(Debug, Clone)]
struct ImportRef {
    target: String,
    line: u32,
}

pub fn check(root: &Path, project: &Project, config: &Config, policies: &Policies) -> Vec<Finding> {
    let mut findings = Vec::new();
    let files = walk_files(root, config);
    let ownership = if policies.architecture.enforce_boundaries {
        load_ownership(root, &policies.architecture.ownership_file)
    } else {
        Vec::new()
    };

    let rust_use =
        Regex::new(r"^\s*use\s+([A-Za-z0-9_:*{}<> ,]+);").expect("static rust use regex is valid");
    let py_from = Regex::new(r"^\s*from\s+([A-Za-z0-9_.]+)\s+import\b")
        .expect("static python from regex is valid");
    let py_import = Regex::new(r"^\s*import\s+([A-Za-z0-9_., ]+)")
        .expect("static python import regex is valid");
    let js_import = Regex::new(
        r#"(?:import|export)\s+(?:[^'"\n]*?\s+from\s+)?['"]([^'"]+)['"]|require\(\s*['"]([^'"]+)['"]\s*\)"#,
    )
    .expect("static js import regex is valid");

    let mut modules: BTreeSet<String> = BTreeSet::new();
    let mut file_imports: BTreeMap<String, Vec<ImportRef>> = BTreeMap::new();
    let mut file_classes: BTreeMap<String, FileClass> = BTreeMap::new();

    for (rel, abs) in &files {
        let class = project
            .files
            .iter()
            .find(|c| normalize_rel(&c.path) == *rel)
            .map(|c| c.class)
            .unwrap_or_else(|| infer_file_class(rel));
        file_classes.insert(rel.clone(), class);
        if let Some(module) = module_of(rel) {
            modules.insert(module);
        }
        let Some(language) = Language::from_extension(extension_of(rel)) else {
            continue;
        };
        let Some(content) = read_text(abs) else {
            continue;
        };
        let mut imports = Vec::new();
        for (idx, line) in content.lines().enumerate() {
            let line_no = (idx + 1) as u32;
            let mut targets: Vec<String> = Vec::new();
            match language {
                Language::Rust => {
                    if let Some(caps) = rust_use.captures(line) {
                        targets.push(caps[1].trim().to_string());
                    }
                }
                Language::Python => {
                    if let Some(caps) = py_from.captures(line) {
                        targets.push(caps[1].to_string());
                    } else if let Some(caps) = py_import.captures(line) {
                        for part in caps[1].split(',') {
                            let name = part.trim();
                            if !name.is_empty() {
                                targets.push(name.to_string());
                            }
                        }
                    }
                }
                Language::JavaScript | Language::TypeScript => {
                    for caps in js_import.captures_iter(line) {
                        let target = caps.get(1).or_else(|| caps.get(2)).map(|m| m.as_str());
                        if let Some(target) = target {
                            targets.push(target.to_string());
                        }
                    }
                }
            }
            for target in targets {
                imports.push(ImportRef {
                    target,
                    line: line_no,
                });
            }
        }
        file_imports.insert(rel.clone(), imports);
    }

    // Forbidden imports and ownership roots.
    for (rel, imports) in &file_imports {
        let is_source = matches!(
            file_classes.get(rel).copied().unwrap_or(FileClass::Unknown),
            FileClass::ApplicationSource | FileClass::Test
        );
        if !is_source {
            continue;
        }
        for (from_glob, forbidden) in &policies.architecture.forbidden_imports {
            if !path_matches_glob(from_glob, rel) {
                continue;
            }
            for import in imports {
                if forbidden_import_matches(forbidden, &import.target) {
                    findings.push(rule_finding(
                        "KZN-ARCH-001",
                        rel,
                        format!(
                            "Forbidden import '{}' violates rule '{}'",
                            import.target, forbidden
                        ),
                        Some(import.line),
                    ));
                }
            }
        }
        if !ownership.is_empty()
            && !ownership
                .iter()
                .any(|(glob, _)| path_matches_glob(glob, rel))
        {
            findings.push(rule_finding(
                "KZN-ARCH-003",
                rel,
                format!("Source file '{rel}' is outside declared ownership roots"),
                None,
            ));
        }
    }

    if policies.architecture.reject_circular_dependencies {
        findings.extend(cycle_findings(&file_imports, &modules));
    }

    dedup_findings(findings)
}

fn load_ownership(root: &Path, rel_path: &str) -> Vec<(String, String)> {
    let path = root.join(normalize_rel(rel_path));
    if !path.is_file() {
        return Vec::new();
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(value) = serde_yaml::from_str::<Value>(&text) else {
        return Vec::new();
    };
    parse_ownership(&value)
}

/// Parse simple ownership documents: `owners:` list of `{path, owner}`, a list
/// of `{path, owner}`, or a direct `path: owner` mapping.
fn parse_ownership(value: &Value) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    match value {
        Value::Mapping(map) => {
            if let Some(nested) = map.get("owners").or_else(|| map.get("roots")) {
                entries.extend(parse_ownership(nested));
            }
            for (key, val) in map {
                if let Some(key_str) = key.as_str() {
                    if matches!(key_str, "version" | "owners" | "roots") {
                        continue;
                    }
                    if let Some(owner) = ownership_owner(val) {
                        entries.push((key_str.to_string(), owner));
                    }
                }
            }
        }
        Value::Sequence(seq) => {
            for item in seq {
                if let Some(map) = item.as_mapping() {
                    let path = map
                        .get("path")
                        .or_else(|| map.get("glob"))
                        .and_then(Value::as_str);
                    let owner = map.get("owner").and_then(ownership_owner);
                    if let (Some(path), Some(owner)) = (path, owner) {
                        entries.push((path.to_string(), owner));
                    }
                }
            }
        }
        _ => {}
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    entries.dedup();
    entries
}

fn ownership_owner(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Mapping(map) => map
            .get("owner")
            .or_else(|| map.get("module"))
            .and_then(Value::as_str)
            .map(str::to_string),
        _ => None,
    }
}

fn forbidden_import_matches(pattern: &str, import: &str) -> bool {
    if pattern.contains(['*', '?', '[']) {
        super::glob_match(pattern, import)
    } else {
        import == pattern || import.contains(pattern)
    }
}

fn module_of(rel: &str) -> Option<String> {
    let p = normalize_rel(rel);
    let segs: Vec<&str> = p.split('/').collect();
    if segs.len() < 2 {
        return None;
    }
    let module = if matches!(
        segs[0],
        "src" | "lib" | "app" | "pkg" | "python" | "packages"
    ) {
        segs[1]
    } else {
        segs[0]
    };
    Some(module.split('.').next().unwrap_or(module).to_string())
}

fn cycle_findings(
    file_imports: &BTreeMap<String, Vec<ImportRef>>,
    modules: &BTreeSet<String>,
) -> Vec<Finding> {
    if modules.len() < 2 {
        return Vec::new();
    }
    let mut edges: BTreeMap<(String, String), (String, u32)> = BTreeMap::new();
    for (rel, imports) in file_imports {
        let Some(from_module) = module_of(rel) else {
            continue;
        };
        let base_dir = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        for import in imports {
            let target_module = resolve_internal_module(rel, base_dir, &import.target, modules);
            if let Some(target) = target_module {
                if target != from_module {
                    edges
                        .entry((from_module.clone(), target))
                        .or_insert_with(|| (rel.clone(), import.line));
                }
            }
        }
    }

    let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (from, to) in edges.keys() {
        adj.entry(from.clone()).or_default().push(to.clone());
    }

    let mut cycles: BTreeMap<Vec<String>, (String, u32)> = BTreeMap::new();
    let mut steps = 0usize;
    for start in modules {
        let mut path = vec![start.clone()];
        let mut visited = BTreeSet::new();
        visited.insert(start.clone());
        dfs_cycles(
            start,
            start,
            &adj,
            &edges,
            &mut path,
            &mut visited,
            &mut cycles,
            &mut steps,
        );
    }

    cycles
        .into_iter()
        .map(|(cycle, (path, line))| {
            let mut chain = cycle.clone();
            chain.push(cycle[0].clone());
            rule_finding(
                "KZN-ARCH-002",
                &path,
                format!("Circular module dependency: {}", chain.join(" -> ")),
                Some(line),
            )
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn dfs_cycles(
    start: &str,
    current: &str,
    adj: &BTreeMap<String, Vec<String>>,
    edges: &BTreeMap<(String, String), (String, u32)>,
    path: &mut Vec<String>,
    visited: &mut BTreeSet<String>,
    cycles: &mut BTreeMap<Vec<String>, (String, u32)>,
    steps: &mut usize,
) {
    *steps += 1;
    if *steps > 20_000 {
        return;
    }
    let Some(nexts) = adj.get(current) else {
        return;
    };
    for next in nexts {
        if next == start && path.len() >= 2 {
            let cycle_key = canonical_cycle(path);
            // Only record from the lexicographically smallest node to dedup rotations.
            if cycle_key[0] == start && !cycles.contains_key(&cycle_key) {
                if let Some(edge) = edges.get(&(path[path.len() - 1].clone(), start.to_string())) {
                    cycles.insert(cycle_key, edge.clone());
                }
            }
            continue;
        }
        if visited.contains(next) || next.as_str() < start {
            continue;
        }
        visited.insert(next.clone());
        path.push(next.clone());
        dfs_cycles(start, next, adj, edges, path, visited, cycles, steps);
        path.pop();
        visited.remove(next);
    }
}

fn canonical_cycle(path: &[String]) -> Vec<String> {
    if path.is_empty() {
        return Vec::new();
    }
    let min_pos = path
        .iter()
        .enumerate()
        .min_by_key(|(_, node)| node.as_str())
        .map(|(i, _)| i)
        .unwrap_or(0);
    let rotated: Vec<String> = path[min_pos..]
        .iter()
        .chain(path[..min_pos].iter())
        .cloned()
        .collect();
    rotated
}

fn resolve_internal_module(
    _file_path: &str,
    base_dir: &str,
    import: &str,
    modules: &BTreeSet<String>,
) -> Option<String> {
    if let Some(rest) = import.strip_prefix("crate::") {
        let first = rest.split("::").next()?;
        let name = first.split('{').next()?.trim();
        return modules.contains(name).then(|| name.to_string());
    }
    if import.starts_with('.') {
        let joined = if base_dir.is_empty() {
            crate::model::normalize_path(Path::new(import))
        } else {
            crate::model::normalize_path(&Path::new(base_dir).join(import))
        };
        let rel = joined.to_string_lossy().replace('\\', "/");
        return module_of(&rel).filter(|m| modules.contains(m));
    }
    let first = import.split(['/', '.', ':']).next()?;
    modules.contains(first).then(|| first.to_string())
}
