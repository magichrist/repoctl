//! TypeScript language adapter: JS capabilities plus `tsc --noEmit`.

use crate::adapters::javascript::{
    build_js_ts, into_task, make_cap, package_cwd, packages_for, posix, relative_path_from_package,
    select, source_tasks as js_source_tasks, tool, unavailable, Capability,
};
use crate::config::schema::Config;
use crate::model::{Language, Package, Project, Requirement, Task, TaskKind, Tool};

const LANG: Language = Language::TypeScript;

pub fn tools(project: &Project, config: &Config) -> Vec<Tool> {
    build(project, config).into_iter().map(|c| c.tool).collect()
}

pub fn tasks(project: &Project, config: &Config) -> Vec<Task> {
    build(project, config).into_iter().map(into_task).collect()
}

fn relative_to_pkg(pkg_cwd: &str, root_relative: &str) -> String {
    if pkg_cwd == "." || pkg_cwd.is_empty() {
        return root_relative.to_string();
    }
    let depth = pkg_cwd.split('/').filter(|s| !s.is_empty()).count();
    let prefix = "../".repeat(depth);
    format!("{prefix}{root_relative}")
}

/// Locate a `tsconfig.json` for a package, first inside the package and then at
/// the repository root. Returns the path relative to the package cwd.
fn find_tsconfig(project: &Project, pkg_cwd: &str) -> Option<String> {
    let local = if pkg_cwd == "." {
        "tsconfig.json".to_string()
    } else {
        format!("{pkg_cwd}/tsconfig.json")
    };
    if project.root.join(&local).is_file() {
        return Some("tsconfig.json".to_string());
    }

    for file in &project.files {
        let normalized = posix(&file.path).trim_start_matches('/').to_string();
        if normalized == local || normalized.ends_with(&format!("/{local}")) {
            return Some("tsconfig.json".to_string());
        }
    }

    if project.root.join("tsconfig.json").is_file() {
        return Some(relative_to_pkg(pkg_cwd, "tsconfig.json"));
    }
    None
}

fn typecheck_cap(
    project: &Project,
    config: &Config,
    pkg: &Package,
    pkg_cwd: &str,
    label_suffix: &str,
) -> Capability {
    let configured = select(config, LANG, "typechecker", "tsc");
    let name = match configured.as_str() {
        "tsc" => "tsc",
        "tsgo" => "tsgo",
        other => other,
    };
    let mut cap = make_cap(
        pkg,
        LANG,
        "typecheck",
        TaskKind::Typecheck,
        format!("TypeScript type check{label_suffix}"),
        tool(
            LANG,
            name,
            Vec::new(),
            Requirement::Required,
            "Type-check TypeScript with the configured compiler",
            "Install TypeScript (e.g. `npm install -D typescript`).",
        ),
    );

    if !matches!(configured.as_str(), "tsc" | "tsgo") {
        unavailable(
            &mut cap,
            format!("Unknown configured TypeScript type checker '{configured}'"),
            &["tsc", "tsgo"],
            &configured,
        );
        return cap;
    }

    match find_tsconfig(project, pkg_cwd) {
        Some(tsconfig) => {
            cap.tool.args = vec!["--noEmit".to_string(), "-p".to_string(), tsconfig];
            cap.tool.purpose = "Type-check TypeScript without emitting files".to_string();
        }
        None => {
            cap.tool.requirement = Requirement::Unavailable;
            cap.unavailable_reason = Some(format!(
                "No tsconfig.json found for TypeScript package '{pkg_cwd}'"
            ));
        }
    }
    cap
}

fn build(project: &Project, config: &Config) -> Vec<Capability> {
    let mut caps = Vec::new();
    for pkg in packages_for(project, LANG) {
        let mut single = project.clone();
        single.packages = vec![pkg.clone()];
        let mut pkg_caps = build_js_ts(&single, config, LANG);
        let pkg_cwd = package_cwd(&pkg);
        let label_suffix = if pkg.root == "." {
            String::new()
        } else {
            format!(" ({})", pkg.root)
        };
        let typecheck = typecheck_cap(project, config, &pkg, &pkg_cwd, &label_suffix);
        let insert_at = pkg_caps
            .iter()
            .position(|cap| cap.kind == TaskKind::Lint)
            .map(|i| i + 1)
            .unwrap_or(0);
        pkg_caps.insert(insert_at, typecheck);
        caps.extend(pkg_caps);
    }
    caps
}

/// Create tasks for TypeScript detected only via source files (no package
/// manifest). Delegates to the JS source tasks for format/lint/test, then adds
/// a `tsc --noEmit` typecheck step.
pub(crate) fn source_tasks(
    project: &Project,
    config: &Config,
    source_roots: &[String],
) -> Vec<Task> {
    let mut tasks = js_source_tasks(project, config, LANG, source_roots);

    // Type check with tsc --noEmit.
    let configured = select(config, LANG, "typechecker", "tsc");
    let name = match configured.as_str() {
        "tsc" => "tsc",
        "tsgo" => "tsgo",
        other => other,
    };
    let mut cap = make_cap(
        &Package {
            root: ".".to_string(),
            name: project.name.clone(),
            language: LANG,
            manifest: String::new(),
            lockfile: None,
            package_manager: None,
            toolchain: None,
            source_roots: source_roots.to_vec(),
            test_roots: Vec::new(),
            dependencies: Vec::new(),
            workspace: None,
        },
        LANG,
        "typecheck",
        TaskKind::Typecheck,
        format!("TypeScript type check"),
        tool(
            LANG,
            name,
            Vec::new(),
            Requirement::Required,
            "Type-check TypeScript without emitting files",
            "Install TypeScript (e.g. `npm install -D typescript`).",
        ),
    );

    if !matches!(configured.as_str(), "tsc" | "tsgo") {
        unavailable(
            &mut cap,
            format!("Unknown configured TypeScript type checker '{configured}'"),
            &["tsc", "tsgo"],
            &configured,
        );
        tasks.push(into_task(cap));
        return tasks;
    }

    match find_tsconfig(project, ".") {
        Some(tsconfig) => {
            cap.tool.args = vec!["--noEmit".to_string(), "-p".to_string(), tsconfig];
            cap.tool.purpose = "Type-check TypeScript without emitting files".to_string();
        }
        None => {
            cap.tool.requirement = Requirement::Unavailable;
            cap.unavailable_reason =
                Some("No tsconfig.json found for TypeScript source files".to_string());
        }
    }
    tasks.push(into_task(cap));

    tasks
}
