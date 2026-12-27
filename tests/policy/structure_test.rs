use std::fs;

use repoctl::config::schema::{Config, Policies};
use repoctl::model::Project;
use repoctl::policy::structure;
use tempfile::TempDir;

fn empty_config() -> Config {
    Config::default()
}

fn empty_policies() -> Policies {
    Policies::default()
}

fn empty_project() -> Project {
    Project {
        root: std::path::PathBuf::from("/tmp/test"),
        name: "test".to_string(),
        languages: vec![],
        packages: vec![],
        workspaces: vec![],
        files: vec![],
        counts: Default::default(),
        excluded: vec![],
    }
}

fn write_file(tmp: &TempDir, rel: &str, content: &str) {
    let path = tmp.path().join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, content).unwrap();
}

#[test]
fn structure_detects_accidental_files() {
    let tmp = TempDir::new().unwrap();
    write_file(&tmp, ".DS_Store", "binary");
    write_file(&tmp, "Thumbs.db", "binary");
    write_file(&tmp, "desktop.ini", "ini");
    write_file(&tmp, "src/main.py.swp", "swap");
    write_file(&tmp, "lib/foo.orig", "orig");
    write_file(&tmp, "app/reject.rej", "rej");
    write_file(&tmp, "notes.log", "log");
    write_file(&tmp, "temp.tmp", "tmp");

    let config = empty_config();
    let policies = empty_policies();
    let project = empty_project();
    let findings = structure::check(tmp.path(), &project, &config, &policies);

    let ids: Vec<&str> = findings.iter().map(|f| f.rule_id.as_str()).collect();
    assert!(
        ids.contains(&"KZN-STR-001"),
        "should detect accidental files"
    );
    let log_findings: Vec<_> = findings
        .iter()
        .filter(|f| f.path.ends_with(".log"))
        .collect();
    assert!(!log_findings.is_empty(), "should detect .log files");
}

#[test]
fn structure_detects_misplaced_root_module() {
    let tmp = TempDir::new().unwrap();
    write_file(&tmp, "rogue_module.py", "print('hello')\n");
    write_file(&tmp, "setup.py", "from setuptools import setup\n");

    let config = empty_config();
    let policies = empty_policies();
    let project = empty_project();
    let findings = structure::check(tmp.path(), &project, &config, &policies);

    let misplaced: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-STR-002")
        .collect();
    assert!(
        misplaced.iter().any(|f| f.path == "rogue_module.py"),
        "should detect misplaced root module"
    );
    // setup.py is a conventional root file, should not be flagged
    assert!(
        !misplaced.iter().any(|f| f.path == "setup.py"),
        "setup.py should not be flagged as misplaced"
    );
}

#[test]
fn structure_oversized_directory_warns() {
    let tmp = TempDir::new().unwrap();
    // Create more than 500 files in one directory
    for i in 0..501 {
        write_file(&tmp, &format!("bigdir/file_{i}.txt"), "content");
    }

    let config = empty_config();
    let policies = empty_policies();
    let project = empty_project();
    let findings = structure::check(tmp.path(), &project, &config, &policies);

    let oversized: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-STR-003")
        .collect();
    assert!(
        !oversized.is_empty(),
        "should warn about oversized directory"
    );
}

#[test]
fn structure_generated_files_in_source() {
    let tmp = TempDir::new().unwrap();
    write_file(&tmp, "src/generated.min.js", "// generated content\n");
    write_file(&tmp, "src/foo_generated.py", "# auto-generated\n");

    let mut config = empty_config();
    config.detection.classify_generated = true;
    let policies = empty_policies();
    let project = empty_project();
    let findings = structure::check(tmp.path(), &project, &config, &policies);

    let generated: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-STR-004")
        .collect();
    assert!(
        !generated.is_empty(),
        "should detect generated files in source"
    );
}

#[test]
fn structure_excludes_generated_from_size_rules() {
    let tmp = TempDir::new().unwrap();
    // Generate a large file in a generated directory (should be excluded)
    let mut content = String::new();
    for _ in 0..1000 {
        content.push_str("generated line\n");
    }
    write_file(&tmp, "target/generated_code.rs", &content);

    let mut config = empty_config();
    config.detection.classify_generated = true;
    let policies = empty_policies();
    let project = empty_project();
    let findings = structure::check(tmp.path(), &project, &config, &policies);

    let oversized: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-SRC-001")
        .collect();
    assert!(
        oversized.is_empty(),
        "generated/vendor/build files should be excluded from size rules"
    );
}

#[test]
fn structure_detects_large_file() {
    let tmp = TempDir::new().unwrap();
    let mut content = String::new();
    for _ in 0..900 {
        content.push_str("fn foo() {}\n");
    }
    write_file(&tmp, "src/big_file.rs", &content);

    let config = empty_config();
    let policies = empty_policies();
    let project = empty_project();
    let findings = structure::check(tmp.path(), &project, &config, &policies);

    let large: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-SRC-001")
        .collect();
    assert!(!large.is_empty(), "should detect oversized source file");
}

#[test]
fn structure_detects_long_function() {
    let tmp = TempDir::new().unwrap();
    let mut content = String::new();
    content.push_str("def long_function():\n");
    for _ in 0..100 {
        content.push_str("    pass\n");
    }
    write_file(&tmp, "src/long.py", &content);

    let config = empty_config();
    let policies = empty_policies();
    let project = empty_project();
    let findings = structure::check(tmp.path(), &project, &config, &policies);

    let long_fn: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-SRC-002")
        .collect();
    assert!(!long_fn.is_empty(), "should detect long function");
}

#[test]
fn structure_detects_high_complexity() {
    let tmp = TempDir::new().unwrap();
    let content = "def complex():\n    if a:\n        if b:\n            if c:\n                if d:\n                    if e:\n                        if f:\n                            if g:\n                                if h:\n                                    if i:\n                                        if j:\n                                            return True\n";
    write_file(&tmp, "src/complex.py", content);

    let config = empty_config();
    let policies = empty_policies();
    let project = empty_project();
    let findings = structure::check(tmp.path(), &project, &config, &policies);

    let complex: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-SRC-003")
        .collect();
    assert!(
        !complex.is_empty(),
        "should detect high cyclomatic complexity"
    );
}

#[test]
fn structure_ignores_long_sql_templates_urls() {
    let tmp = TempDir::new().unwrap();
    let content = "SELECT * FROM very_long_table_name_with_many_columns_and_joins_that_goes_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on_and_on;\n";
    write_file(&tmp, "src/query.sql", content);

    let config = empty_config();
    let policies = empty_policies();
    let project = empty_project();
    let findings = structure::check(tmp.path(), &project, &config, &policies);

    // .sql files are not recognized as source languages, should not trigger size rules
    let size_findings: Vec<_> = findings
        .iter()
        .filter(|f| f.rule_id == "KZN-SRC-001" || f.rule_id == "KZN-SRC-002")
        .collect();
    assert!(
        size_findings.is_empty(),
        "SQL files should not trigger source size rules"
    );
}
