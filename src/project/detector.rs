//! Passive project discovery: language evidence, packages, and workspaces.
//!
//! Manifests are parsed as data only; no project scripts are ever executed.
//! All paths in the resulting model are repository-relative POSIX strings.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use regex::Regex;

use crate::config::load::symlink_inside_root;
use crate::config::schema::{Config, LanguagesSetting};
use crate::error::Result;
use crate::model::{
    Classification, DetectionEvidence, EvidenceKind, FileClass, FileCounts, Language,
    LanguageDetection, Package, Project, Workspace,
};

const MAX_EXTENSION_EVIDENCE: usize = 8;
const MAX_EVIDENCE_PER_LANGUAGE: usize = 64;

pub fn detect(root: &Path, config: &Config) -> Result<Project> {
    let files = crate::project::scanner::scan(root, config)?;
    let evidence = evidence_files(&files);
    let rel_paths: Vec<String> = evidence.iter().map(|c| c.path.clone()).collect();
    let languages = detect_languages_impl(&evidence, &rel_paths, root, config);
    let (packages, workspaces) = detect_packages_impl(root, config, &rel_paths);

    let mut counts = FileCounts {
        total: files.len(),
        ..FileCounts::default()
    };
    for file in &files {
        match file.class {
            FileClass::ApplicationSource | FileClass::ExampleOrFixture => counts.source += 1,
            FileClass::Test => counts.tests += 1,
            FileClass::Configuration => counts.configuration += 1,
            FileClass::Generated => counts.generated += 1,
            FileClass::Vendored => counts.vendored += 1,
            FileClass::BuildOutput => counts.build_output += 1,
            FileClass::Unknown => counts.unknown += 1,
        }
    }

    let mut excluded = config.paths.exclude.clone();
    if !excluded.iter().any(|p| p == ".git") {
        excluded.push(".git".to_string());
    }
    for pattern in crate::project::scanner::read_gitignore(root) {
        if !excluded.contains(&pattern) {
            excluded.push(pattern);
        }
    }
    excluded.sort();
    excluded.dedup();

    let name = config
        .project
        .name
        .clone()
        .or_else(|| {
            packages
                .iter()
                .find(|p| p.root == ".")
                .map(|p| p.name.clone())
        })
        .unwrap_or_else(|| project_dir_name(root));

    Ok(Project {
        root: root.to_path_buf(),
        name,
        languages,
        packages,
        workspaces,
        files,
        counts,
        excluded,
    })
}

pub fn detect_languages(
    files: &[Classification],
    root: &Path,
    config: &Config,
) -> Vec<LanguageDetection> {
    let evidence = evidence_files(files);
    let rel_paths = evidence.iter().map(|c| c.path.clone()).collect::<Vec<_>>();
    detect_languages_impl(&evidence, &rel_paths, root, config)
}

pub fn detect_packages(root: &Path, config: &Config) -> (Vec<Package>, Vec<Workspace>) {
    let rel_paths = rel_paths(root, config);
    detect_packages_impl(root, config, &rel_paths)
}

/// Only implementation source, tests, and manifests infer project languages.
/// Fixtures, examples, generated files, vendored code, and build outputs must
/// never introduce phantom languages or packages into agent context or gates.
fn evidence_files(files: &[Classification]) -> Vec<Classification> {
    files
        .iter()
        .filter(|f| {
            !matches!(
                f.class,
                FileClass::ExampleOrFixture
                    | FileClass::Generated
                    | FileClass::Vendored
                    | FileClass::BuildOutput
            )
        })
        .cloned()
        .collect()
}

fn rel_paths(root: &Path, config: &Config) -> Vec<String> {
    crate::project::scanner::scan(root, config)
        .map(|files| {
            evidence_files(&files)
                .into_iter()
                .map(|f| f.path.clone())
                .collect()
        })
        .unwrap_or_default()
}

fn project_dir_name(root: &Path) -> String {
    fs::canonicalize(root)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| ".".to_string())
}

fn read_text(root: &Path, rel: &str) -> Option<String> {
    let path = root.join(rel);
    if !symlink_inside_root(root, &path) || !path.is_file() {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn has_dir(root: &Path, rel: &str) -> bool {
    let path = root.join(rel);
    symlink_inside_root(root, &path) && path.is_dir()
}

fn join_rel(dir: &str, child: &str) -> String {
    if dir == "." {
        child.to_string()
    } else {
        format!("{dir}/{child}")
    }
}

fn dir_of(rel: &str) -> String {
    match rel.rsplit_once('/') {
        Some((dir, _)) => dir.to_string(),
        None => ".".to_string(),
    }
}

fn contains_path(paths: &[String], rel: &str) -> bool {
    paths.iter().any(|p| p == rel)
}

fn matching_paths(paths: &[String], predicate: impl Fn(&str) -> bool) -> Vec<&str> {
    let mut out: Vec<&str> = paths
        .iter()
        .map(String::as_str)
        .filter(|p| predicate(p))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

// ---------------------------------------------------------------------------
// Language detection
// ---------------------------------------------------------------------------

fn detect_languages_impl(
    files: &[Classification],
    rel_paths: &[String],
    root: &Path,
    config: &Config,
) -> Vec<LanguageDetection> {
    if !config.detection.enabled {
        return Vec::new();
    }

    let explicit: Option<Vec<Language>> = match &config.project.languages {
        LanguagesSetting::Explicit(list) => Some(list.clone()),
        LanguagesSetting::Auto(_) => None,
    };
    let allowed: Vec<Language> = Language::ALL
        .iter()
        .copied()
        .filter(|lang| config.detection.supported.contains(lang))
        .filter(|lang| explicit.as_ref().map_or(true, |list| list.contains(lang)))
        .collect();

    // Shared evidence sources from manifests / lockfiles / toolchain files.
    let cargo_manifests = matching_paths(rel_paths, |p| {
        p == "Cargo.toml" || p.ends_with("/Cargo.toml")
    });
    let cargo_locks = matching_paths(rel_paths, |p| {
        p == "Cargo.lock" || p.ends_with("/Cargo.lock")
    });
    let rust_toolchains = matching_paths(rel_paths, |p| {
        p == "rust-toolchain.toml" || p == "rust-toolchain" || p.ends_with("/rust-toolchain.toml")
    });
    let package_jsons = matching_paths(rel_paths, |p| {
        p == "package.json" || p.ends_with("/package.json")
    });
    let npm_locks = matching_paths(rel_paths, |p| {
        p == "package-lock.json" || p.ends_with("/package-lock.json")
    });
    let pnpm_locks = matching_paths(rel_paths, |p| {
        p == "pnpm-lock.yaml" || p.ends_with("/pnpm-lock.yaml")
    });
    let yarn_locks = matching_paths(rel_paths, |p| p == "yarn.lock" || p.ends_with("/yarn.lock"));
    let tsconfigs = matching_paths(rel_paths, |p| {
        p == "tsconfig.json" || p.ends_with("/tsconfig.json")
    });
    let pyprojects = matching_paths(rel_paths, |p| {
        p == "pyproject.toml" || p.ends_with("/pyproject.toml")
    });
    let python_locks = matching_paths(rel_paths, |p| {
        p == "uv.lock"
            || p == "poetry.lock"
            || p == "Pipfile.lock"
            || p.ends_with("/uv.lock")
            || p.ends_with("/poetry.lock")
            || p == "Pipfile"
            || p.starts_with("requirements")
            || p.contains("/requirements")
    });
    let python_conventional = matching_paths(rel_paths, |p| {
        p == "setup.py"
            || p == "setup.cfg"
            || p.ends_with("/setup.py")
            || p.ends_with("/setup.cfg")
            || p.starts_with("requirements")
            || p.contains("/requirements")
    });

    let js_extension_count = source_file_count(files, Language::JavaScript);
    let ts_extension_count = source_file_count(files, Language::TypeScript);
    let ts_package_dependency = package_jsons.iter().any(|p| {
        read_text(root, p)
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .map(|v| {
                has_dependency(&v, "dependencies", "typescript")
                    || has_dependency(&v, "devDependencies", "typescript")
            })
            .unwrap_or(false)
    });
    let has_ts_indicators =
        ts_extension_count > 0 || !tsconfigs.is_empty() || ts_package_dependency;
    let js_manifest_allowed = !has_ts_indicators || js_extension_count > 0;

    let mut results = Vec::new();
    for language in allowed {
        let mut evidence = Vec::new();
        let mut manifest_paths = BTreeSet::new();

        let ext_files: Vec<&Classification> = files
            .iter()
            .filter(|f| {
                f.language == Some(language)
                    && matches!(
                        f.class,
                        FileClass::ApplicationSource
                            | FileClass::Test
                            | FileClass::ExampleOrFixture
                    )
            })
            .collect();
        for file in ext_files.iter().take(MAX_EXTENSION_EVIDENCE) {
            evidence.push(DetectionEvidence::new(
                EvidenceKind::Extension,
                file.path.clone(),
                Some(format!("{} file", file.class.as_str())),
            ));
        }

        let file_count = files
            .iter()
            .filter(|f| {
                f.language == Some(language)
                    && !matches!(
                        f.class,
                        FileClass::Generated | FileClass::Vendored | FileClass::BuildOutput
                    )
            })
            .count();

        match language {
            Language::Rust => {
                for path in &cargo_manifests {
                    evidence.push(DetectionEvidence::new(
                        EvidenceKind::Manifest,
                        (*path).to_string(),
                        Some("Cargo.toml".to_string()),
                    ));
                    manifest_paths.insert((*path).to_string());
                }
                for path in &cargo_locks {
                    evidence.push(DetectionEvidence::new(
                        EvidenceKind::Lockfile,
                        (*path).to_string(),
                        Some("Cargo.lock".to_string()),
                    ));
                }
                for path in &rust_toolchains {
                    evidence.push(DetectionEvidence::new(
                        EvidenceKind::Toolchain,
                        (*path).to_string(),
                        Some("rust toolchain".to_string()),
                    ));
                }
                if has_cargo_workspace(root, &cargo_manifests) {
                    evidence.push(DetectionEvidence::new(
                        EvidenceKind::Workspace,
                        "Cargo.toml".to_string(),
                        Some("cargo workspace".to_string()),
                    ));
                }
            }
            Language::Python => {
                for path in &pyprojects {
                    evidence.push(DetectionEvidence::new(
                        EvidenceKind::Manifest,
                        (*path).to_string(),
                        Some("pyproject.toml".to_string()),
                    ));
                    manifest_paths.insert((*path).to_string());
                }
                for path in &python_locks {
                    evidence.push(DetectionEvidence::new(
                        EvidenceKind::Lockfile,
                        (*path).to_string(),
                        Some("python dependency file".to_string()),
                    ));
                }
                for path in &python_conventional {
                    evidence.push(DetectionEvidence::new(
                        EvidenceKind::ConventionalPath,
                        (*path).to_string(),
                        Some("python packaging file".to_string()),
                    ));
                }
                if has_python_workspace(root, &pyprojects) {
                    evidence.push(DetectionEvidence::new(
                        EvidenceKind::Workspace,
                        "pyproject.toml".to_string(),
                        Some("python workspace".to_string()),
                    ));
                }
            }
            Language::JavaScript | Language::TypeScript => {
                let add_pkg_manifest = match language {
                    Language::JavaScript => js_manifest_allowed,
                    Language::TypeScript => has_ts_indicators,
                    _ => false,
                };
                if add_pkg_manifest {
                    for path in &package_jsons {
                        evidence.push(DetectionEvidence::new(
                            EvidenceKind::Manifest,
                            (*path).to_string(),
                            Some("package.json".to_string()),
                        ));
                        manifest_paths.insert((*path).to_string());
                    }
                }
                for path in npm_locks
                    .iter()
                    .chain(pnpm_locks.iter())
                    .chain(yarn_locks.iter())
                {
                    if language == Language::JavaScript && !js_manifest_allowed {
                        continue;
                    }
                    if language == Language::TypeScript && !has_ts_indicators {
                        continue;
                    }
                    evidence.push(DetectionEvidence::new(
                        EvidenceKind::Lockfile,
                        (*path).to_string(),
                        Some("javascript/typescript lockfile".to_string()),
                    ));
                }
                if language == Language::TypeScript {
                    for path in &tsconfigs {
                        evidence.push(DetectionEvidence::new(
                            EvidenceKind::Toolchain,
                            (*path).to_string(),
                            Some("TypeScript configuration".to_string()),
                        ));
                        manifest_paths.insert((*path).to_string());
                    }
                }
                if has_npm_workspace(root, &package_jsons) {
                    evidence.push(DetectionEvidence::new(
                        EvidenceKind::Workspace,
                        "package.json".to_string(),
                        Some("javascript/typescript workspace".to_string()),
                    ));
                }
            }
        }

        if evidence.is_empty() {
            continue;
        }
        evidence.sort_by(|a, b| {
            (a.kind.as_str(), &a.path, &a.detail).cmp(&(b.kind.as_str(), &b.path, &b.detail))
        });
        evidence.dedup();
        evidence.truncate(MAX_EVIDENCE_PER_LANGUAGE);

        let confidence = confidence_for(&evidence, file_count);
        results.push(LanguageDetection {
            language,
            confidence,
            evidence,
            file_count,
            manifest_paths: manifest_paths.into_iter().collect(),
        });
    }
    results
}

fn source_file_count(files: &[Classification], language: Language) -> usize {
    files
        .iter()
        .filter(|f| {
            f.language == Some(language)
                && matches!(
                    f.class,
                    FileClass::ApplicationSource | FileClass::Test | FileClass::ExampleOrFixture
                )
        })
        .count()
}

fn confidence_for(evidence: &[DetectionEvidence], file_count: usize) -> f32 {
    let has = |kind: EvidenceKind| evidence.iter().any(|e| e.kind == kind);
    let has_ext = has(EvidenceKind::Extension);
    let has_manifest = has(EvidenceKind::Manifest);
    let has_conventional = has(EvidenceKind::ConventionalPath);

    let mut score = 0.0_f32;
    if has_ext {
        score += 0.70 + (file_count.min(5) as f32) * 0.01;
    } else if has_conventional {
        score += 0.30;
    }
    if has_manifest {
        score += if has_ext { 0.20 } else { 0.60 };
    } else if has_ext && has_conventional {
        score += 0.05;
    }
    if has(EvidenceKind::Lockfile) {
        score += 0.05;
    }
    if has(EvidenceKind::Toolchain) {
        score += 0.05;
    }
    if has(EvidenceKind::Workspace) {
        score += 0.05;
    }
    score.clamp(0.0, 0.98)
}

fn has_dependency(value: &serde_json::Value, section: &str, name: &str) -> bool {
    value
        .get(section)
        .and_then(serde_json::Value::as_object)
        .map(|map| map.keys().any(|k| k.eq_ignore_ascii_case(name)))
        .unwrap_or(false)
}

fn has_cargo_workspace(root: &Path, manifests: &[&str]) -> bool {
    manifests.iter().any(|p| {
        read_text(root, p)
            .and_then(|text| text.parse::<toml::Value>().ok())
            .map(|v| v.get("workspace").is_some())
            .unwrap_or(false)
    })
}

fn has_npm_workspace(root: &Path, manifests: &[&str]) -> bool {
    manifests.iter().any(|p| {
        read_text(root, p)
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .map(|v| v.get("workspaces").is_some())
            .unwrap_or(false)
    })
}

fn has_python_workspace(root: &Path, manifests: &[&str]) -> bool {
    manifests.iter().any(|p| {
        read_text(root, p)
            .and_then(|text| text.parse::<toml::Value>().ok())
            .map(|v| {
                v.get("tool")
                    .and_then(|t| t.get("uv"))
                    .and_then(|u| u.get("workspace"))
                    .is_some()
                    || v.get("tool")
                        .and_then(|t| t.get("poetry"))
                        .and_then(|po| po.get("packages"))
                        .is_some()
            })
            .unwrap_or(false)
    })
}

// ---------------------------------------------------------------------------
// Package and workspace discovery
// ---------------------------------------------------------------------------

fn detect_packages_impl(
    root: &Path,
    config: &Config,
    rel_paths: &[String],
) -> (Vec<Package>, Vec<Workspace>) {
    let cargo_manifests = matching_paths(rel_paths, |p| {
        p == "Cargo.toml" || p.ends_with("/Cargo.toml")
    });
    let package_jsons = matching_paths(rel_paths, |p| {
        p == "package.json" || p.ends_with("/package.json")
    });
    let pyprojects = matching_paths(rel_paths, |p| {
        p == "pyproject.toml" || p.ends_with("/pyproject.toml")
    });
    let all_dirs: Vec<String> = {
        let mut dirs: BTreeSet<String> = BTreeSet::new();
        for path in rel_paths {
            let mut dir = dir_of(path);
            while dir != "." {
                dirs.insert(dir.clone());
                dir = dir_of(&dir);
            }
        }
        dirs.into_iter().collect()
    };

    let mut workspaces = Vec::new();
    let mut workspace_kinds: BTreeSet<(String, String)> = BTreeSet::new(); // (dir, kind)
    let mut skip_root_packages: BTreeSet<String> = BTreeSet::new(); // "lang:dir"

    // Cargo workspaces
    let cargo_dirs: Vec<String> = cargo_manifests.iter().map(|p| dir_of(p)).collect();
    for manifest in &cargo_manifests {
        let dir = dir_of(manifest);
        let Some(toml) = read_text(root, manifest).and_then(|t| t.parse::<toml::Value>().ok())
        else {
            continue;
        };
        let Some(ws) = toml.get("workspace") else {
            continue;
        };
        let patterns = ws
            .get("members")
            .and_then(toml::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let members = resolve_members(&cargo_dirs, &patterns, &dir);
        workspaces.push(Workspace {
            root: dir.clone(),
            kind: "cargo".to_string(),
            members: members.clone(),
        });
        workspace_kinds.insert((dir.clone(), "cargo".to_string()));
        for member in &members {
            workspace_kinds.insert((member.clone(), "cargo".to_string()));
        }
        if toml.get("package").is_none() {
            skip_root_packages.insert(format!("rust:{dir}"));
        }
        if !config.detection.monorepo {
            break;
        }
    }

    // npm / pnpm / yarn workspaces
    let npm_dirs: Vec<String> = package_jsons.iter().map(|p| dir_of(p)).collect();
    for manifest in &package_jsons {
        let dir = dir_of(manifest);
        let Some(json) = read_text(root, manifest)
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            continue;
        };
        let patterns = workspace_patterns(&json);
        if patterns.is_empty() {
            continue;
        }
        let kind = js_package_manager(&dir, rel_paths).unwrap_or_else(|| "npm".to_string());
        let members = resolve_members(&npm_dirs, &patterns, &dir);
        workspaces.push(Workspace {
            root: dir.clone(),
            kind: kind.clone(),
            members: members.clone(),
        });
        workspace_kinds.insert((dir.clone(), kind.clone()));
        for member in &members {
            workspace_kinds.insert((member.clone(), kind.clone()));
        }
        if json.get("private").and_then(serde_json::Value::as_bool) == Some(true)
            || json
                .get("name")
                .and_then(serde_json::Value::as_str)
                .is_none()
        {
            skip_root_packages.insert(format!("js:{dir}"));
        }
        if !config.detection.monorepo {
            break;
        }
    }

    // Python workspaces (uv / poetry)
    let py_dirs: Vec<String> = pyprojects.iter().map(|p| dir_of(p)).collect();
    for manifest in &pyprojects {
        let dir = dir_of(manifest);
        let Some(toml) = read_text(root, manifest).and_then(|t| t.parse::<toml::Value>().ok())
        else {
            continue;
        };
        let uv_members = toml
            .get("tool")
            .and_then(|t| t.get("uv"))
            .and_then(|u| u.get("workspace"))
            .and_then(|w| w.get("members"))
            .and_then(toml::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let poetry_packages = toml
            .get("tool")
            .and_then(|t| t.get("poetry"))
            .and_then(|po| po.get("packages"))
            .and_then(toml::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| {
                        v.as_str().map(str::to_string).or_else(|| {
                            v.get("include")
                                .and_then(toml::Value::as_str)
                                .map(str::to_string)
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if uv_members.is_empty() && poetry_packages.is_empty() {
            continue;
        }
        let members = resolve_members(&py_dirs, &uv_members, &dir);
        let mut members = members;
        for pkg in poetry_packages {
            let candidate = join_rel(&dir, pkg.trim_end_matches('/'));
            if all_dirs.contains(&candidate) && !members.contains(&candidate) {
                members.push(candidate);
            }
        }
        members.sort();
        workspaces.push(Workspace {
            root: dir.clone(),
            kind: "python".to_string(),
            members: members.clone(),
        });
        workspace_kinds.insert((dir.clone(), "python".to_string()));
        for member in &members {
            workspace_kinds.insert((member.clone(), "python".to_string()));
        }
        if toml.get("project").is_none()
            && toml
                .get("tool")
                .and_then(|t| t.get("poetry"))
                .and_then(|p| p.get("name"))
                .is_none()
        {
            skip_root_packages.insert(format!("python:{dir}"));
        }
        if !config.detection.monorepo {
            break;
        }
    }

    let mut packages = Vec::new();
    for manifest in &cargo_manifests {
        let dir = dir_of(manifest);
        if !config.detection.monorepo && dir != "." {
            continue;
        }
        if skip_root_packages.contains(&format!("rust:{dir}")) {
            continue;
        }
        if let Some(pkg) = rust_package(root, &dir, manifest, rel_paths, &workspace_kinds) {
            packages.push(pkg);
        }
    }
    for manifest in &package_jsons {
        let dir = dir_of(manifest);
        if !config.detection.monorepo && dir != "." {
            continue;
        }
        if skip_root_packages.contains(&format!("js:{dir}")) {
            continue;
        }
        if let Some(pkg) = js_package(root, &dir, manifest, rel_paths, &workspace_kinds) {
            packages.push(pkg);
        }
    }
    for manifest in &pyprojects {
        let dir = dir_of(manifest);
        if !config.detection.monorepo && dir != "." {
            continue;
        }
        if skip_root_packages.contains(&format!("python:{dir}")) {
            continue;
        }
        if let Some(pkg) = python_package(root, &dir, manifest, rel_paths, &workspace_kinds) {
            packages.push(pkg);
        }
    }

    // Root setup.py fallback when no pyproject.toml exists.
    if !contains_path(rel_paths, "pyproject.toml") && contains_path(rel_paths, "setup.py") {
        packages.push(Package {
            root: ".".to_string(),
            name: project_dir_name(root),
            language: Language::Python,
            manifest: "setup.py".to_string(),
            lockfile: python_lockfile(".", rel_paths),
            package_manager: python_package_manager(".", rel_paths),
            toolchain: python_toolchain(root),
            source_roots: python_source_roots(root, ".", rel_paths),
            test_roots: python_test_roots(root, "."),
            dependencies: Vec::new(),
            workspace: None,
        });
    }

    packages.sort_by(|a, b| (&a.root, &a.manifest, &a.name).cmp(&(&b.root, &b.manifest, &b.name)));
    packages.dedup_by(|a, b| a.root == b.root && a.manifest == b.manifest);
    workspaces.sort_by(|a, b| (&a.root, &a.kind).cmp(&(&b.root, &b.kind)));
    workspaces.dedup();
    (packages, workspaces)
}

fn workspace_kind_for(kinds: &BTreeSet<(String, String)>, dir: &str) -> Option<String> {
    kinds
        .iter()
        .find(|(root_dir, _)| dir == root_dir || dir.starts_with(&format!("{root_dir}/")))
        .map(|(_, kind)| kind.clone())
}

fn rust_package(
    root: &Path,
    dir: &str,
    manifest: &str,
    rel_paths: &[String],
    kinds: &BTreeSet<(String, String)>,
) -> Option<Package> {
    let text = read_text(root, manifest)?;
    let value: toml::Value = text.parse().ok()?;
    let name = value
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| fallback_name(root, dir));
    let dependencies = string_keys(value.get("dependencies"));
    let lock = if contains_path(rel_paths, "Cargo.lock") {
        Some("Cargo.lock".to_string())
    } else {
        let local = join_rel(dir, "Cargo.lock");
        contains_path(rel_paths, &local).then_some(local)
    };
    let toolchain = ["rust-toolchain.toml", "rust-toolchain"]
        .iter()
        .find(|candidate| {
            contains_path(rel_paths, candidate)
                || contains_path(rel_paths, &join_rel(dir, candidate))
        })
        .map(|c| (*c).to_string());
    let mut source_roots = Vec::new();
    let src = join_rel(dir, "src");
    if has_dir(root, &src) {
        source_roots.push(src);
    }
    let mut test_roots = Vec::new();
    let tests = join_rel(dir, "tests");
    if has_dir(root, &tests) {
        test_roots.push(tests);
    }
    Some(Package {
        root: dir.to_string(),
        name,
        language: Language::Rust,
        manifest: manifest.to_string(),
        lockfile: lock,
        package_manager: Some("cargo".to_string()),
        toolchain,
        source_roots,
        test_roots,
        dependencies,
        workspace: workspace_kind_for(kinds, dir),
    })
}

fn js_package(
    root: &Path,
    dir: &str,
    manifest: &str,
    rel_paths: &[String],
    kinds: &BTreeSet<(String, String)>,
) -> Option<Package> {
    let text = read_text(root, manifest)?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let name = value
        .get("name")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| fallback_name(root, dir));
    let mut dependencies = BTreeSet::new();
    for section in ["dependencies", "devDependencies"] {
        if let Some(map) = value.get(section).and_then(serde_json::Value::as_object) {
            for key in map.keys() {
                dependencies.insert(key.clone());
            }
        }
    }
    let tsconfig = join_rel(dir, "tsconfig.json");
    let has_tsconfig = contains_path(rel_paths, &tsconfig);
    let package_prefix = if dir == "." {
        String::new()
    } else {
        format!("{dir}/")
    };
    let has_ts_source = rel_paths.iter().any(|p| {
        if !p.starts_with(&package_prefix) {
            return false;
        }
        p.rsplit_once('/')
            .map(|(_, name)| {
                Language::TypeScript
                    .extensions()
                    .iter()
                    .any(|ext| name.ends_with(&format!(".{ext}")))
            })
            .unwrap_or(false)
    });
    let language = if has_tsconfig || dependencies.contains("typescript") || has_ts_source {
        Language::TypeScript
    } else {
        Language::JavaScript
    };
    let package_manager = js_package_manager(dir, rel_paths);
    let mut source_roots = Vec::new();
    for candidate in ["src", "lib"] {
        let rel = join_rel(dir, candidate);
        if has_dir(root, &rel) {
            source_roots.push(rel);
        }
    }
    let mut test_roots = Vec::new();
    for candidate in ["test", "tests", "__tests__"] {
        let rel = join_rel(dir, candidate);
        if has_dir(root, &rel) {
            test_roots.push(rel);
        }
    }
    Some(Package {
        root: dir.to_string(),
        name,
        language,
        manifest: manifest.to_string(),
        lockfile: js_lockfile(dir, rel_paths),
        package_manager,
        toolchain: None,
        source_roots,
        test_roots,
        dependencies: dependencies.into_iter().collect(),
        workspace: workspace_kind_for(kinds, dir),
    })
}

fn python_package(
    root: &Path,
    dir: &str,
    manifest: &str,
    rel_paths: &[String],
    kinds: &BTreeSet<(String, String)>,
) -> Option<Package> {
    let text = read_text(root, manifest)?;
    let value: toml::Value = text.parse().ok()?;
    let name = value
        .get("project")
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
        .or_else(|| {
            value
                .get("tool")
                .and_then(|t| t.get("poetry"))
                .and_then(|p| p.get("name"))
                .and_then(toml::Value::as_str)
        })
        .map(str::to_string)
        .unwrap_or_else(|| fallback_name(root, dir));
    let mut dependencies = BTreeSet::new();
    if let Some(arr) = value
        .get("project")
        .and_then(|p| p.get("dependencies"))
        .and_then(toml::Value::as_array)
    {
        for item in arr.iter().filter_map(toml::Value::as_str) {
            dependencies.insert(dependency_name(item));
        }
    }
    if let Some(map) = value
        .get("tool")
        .and_then(|t| t.get("poetry"))
        .and_then(|p| p.get("dependencies"))
        .and_then(toml::Value::as_table)
    {
        for key in map.keys() {
            if key != "python" {
                dependencies.insert(key.clone());
            }
        }
    }
    Some(Package {
        root: dir.to_string(),
        name,
        language: Language::Python,
        manifest: manifest.to_string(),
        lockfile: python_lockfile(dir, rel_paths),
        package_manager: python_package_manager(dir, rel_paths),
        toolchain: python_toolchain(root),
        source_roots: python_source_roots(root, dir, rel_paths),
        test_roots: python_test_roots(root, dir),
        dependencies: dependencies.into_iter().collect(),
        workspace: workspace_kind_for(kinds, dir),
    })
}

fn fallback_name(root: &Path, dir: &str) -> String {
    if dir == "." {
        project_dir_name(root)
    } else {
        dir.rsplit('/').next().unwrap_or(dir).to_string()
    }
}

fn string_keys(value: Option<&toml::Value>) -> Vec<String> {
    value
        .and_then(toml::Value::as_table)
        .map(|table| table.keys().cloned().collect())
        .unwrap_or_default()
}

fn dependency_name(spec: &str) -> String {
    spec.trim()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .collect()
}

fn workspace_patterns(value: &serde_json::Value) -> Vec<String> {
    match value.get("workspaces") {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_string)
            .collect(),
        Some(serde_json::Value::Object(map)) => map
            .get("packages")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn resolve_members(candidate_dirs: &[String], patterns: &[String], base: &str) -> Vec<String> {
    let mut members = BTreeSet::new();
    for pattern in patterns {
        let cleaned = pattern
            .trim()
            .trim_start_matches("./")
            .trim_end_matches('/');
        if cleaned.is_empty() {
            continue;
        }
        let full = join_rel(base, cleaned);
        let regex_source = format!("^{}$", crate::project::scanner::glob_body(&full));
        let Ok(regex) = Regex::new(&regex_source) else {
            continue;
        };
        for dir in candidate_dirs {
            if dir != base && regex.is_match(dir) {
                members.insert(dir.clone());
            }
        }
    }
    members.into_iter().collect()
}

fn js_lockfile(dir: &str, rel_paths: &[String]) -> Option<String> {
    for name in ["package-lock.json", "pnpm-lock.yaml", "yarn.lock"] {
        let local = join_rel(dir, name);
        if contains_path(rel_paths, &local) {
            return Some(local);
        }
    }
    for name in ["package-lock.json", "pnpm-lock.yaml", "yarn.lock"] {
        if contains_path(rel_paths, name) {
            return Some(name.to_string());
        }
    }
    None
}

fn js_package_manager(dir: &str, rel_paths: &[String]) -> Option<String> {
    let lock = js_lockfile(dir, rel_paths)?;
    match lock.rsplit('/').next().unwrap_or(&lock) {
        "package-lock.json" => Some("npm".to_string()),
        "pnpm-lock.yaml" => Some("pnpm".to_string()),
        "yarn.lock" => Some("yarn".to_string()),
        _ => None,
    }
}

fn python_lockfile(dir: &str, rel_paths: &[String]) -> Option<String> {
    let mut candidates = Vec::new();
    for name in ["uv.lock", "poetry.lock", "Pipfile.lock", "Pipfile"] {
        let local = join_rel(dir, name);
        if contains_path(rel_paths, &local) {
            return Some(local);
        }
    }
    candidates.extend(matching_paths(rel_paths, |p| {
        let base = dir_of(p);
        let name = p.rsplit('/').next().unwrap_or(p);
        base == dir && name.starts_with("requirements")
    }));
    if let Some(first) = candidates.first() {
        return Some((*first).to_string());
    }
    for name in ["uv.lock", "poetry.lock", "Pipfile.lock", "Pipfile"] {
        if contains_path(rel_paths, name) {
            return Some(name.to_string());
        }
    }
    matching_paths(rel_paths, |p| {
        let name = p.rsplit('/').next().unwrap_or(p);
        name.starts_with("requirements")
    })
    .first()
    .map(|p| (*p).to_string())
}

fn python_package_manager(dir: &str, rel_paths: &[String]) -> Option<String> {
    let lock = python_lockfile(dir, rel_paths)?;
    let name = lock.rsplit('/').next().unwrap_or(&lock);
    if name.starts_with("requirements") || name == "Pipfile" || name == "Pipfile.lock" {
        Some("pip".to_string())
    } else if name == "uv.lock" {
        Some("uv".to_string())
    } else if name == "poetry.lock" {
        Some("poetry".to_string())
    } else {
        None
    }
}

fn python_toolchain(root: &Path) -> Option<String> {
    let rel = ".python-version";
    (symlink_inside_root(root, &root.join(rel)) && root.join(rel).is_file())
        .then(|| rel.to_string())
}

fn python_source_roots(root: &Path, dir: &str, rel_paths: &[String]) -> Vec<String> {
    let mut roots = BTreeSet::new();
    let src = join_rel(dir, "src");
    if has_dir(root, &src) {
        roots.insert(src);
    }
    let prefix = if dir == "." {
        String::new()
    } else {
        format!("{dir}/")
    };
    for path in rel_paths {
        let Some(rest) = path.strip_prefix(&prefix) else {
            continue;
        };
        let Some((first, remainder)) = rest.split_once('/') else {
            continue;
        };
        if remainder.is_empty()
            || matches!(
                first,
                "tests"
                    | "test"
                    | "examples"
                    | "example"
                    | "fixtures"
                    | "fixture"
                    | "sample"
                    | "vendor"
                    | "third_party"
                    | "3rdparty"
                    | "dist"
                    | "build"
                    | "target"
                    | "node_modules"
                    | ".repoctl"
                    | ".git"
            )
            || first.starts_with('.')
        {
            continue;
        }
        if remainder.ends_with(".py") || remainder.ends_with(".pyi") {
            roots.insert(join_rel(dir, first));
        }
    }
    roots.into_iter().collect()
}

fn python_test_roots(root: &Path, dir: &str) -> Vec<String> {
    ["tests", "test"]
        .iter()
        .map(|name| join_rel(dir, name))
        .filter(|rel| has_dir(root, rel))
        .collect()
}
