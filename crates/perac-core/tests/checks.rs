use std::fs;
use std::path::PathBuf;

use perac_core::checks;
use perac_core::{CheckReport, Finding, Severity, Workspace};

fn has_finding(report: &CheckReport, rule: &str, severity: Severity) -> bool {
    report
        .details
        .iter()
        .any(|f| f.rule == rule && f.severity == severity)
}

#[test]
fn starter_workspace_passes_all_rules() {
    let starter_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/starter");
    let ws = Workspace::open(starter_root).expect("open templates/starter");
    let report = checks::run(&ws);

    assert!(
        report.ok,
        "expected starter workspace ok=true, problems: {:?}",
        report.problems
    );
    assert!(
        report.problems.is_empty(),
        "unexpected problems: {:?}",
        report.problems
    );
    assert!(report.assets > 0);
    assert!(has_finding(&report, "eval evidence", Severity::Note));
}

#[test]
fn check_catches_dangling_index_row_bad_harness_secret_and_machine_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("skills/bad-skill")).unwrap();
    fs::create_dir_all(root.join("skills/old-skill")).unwrap();
    fs::create_dir_all(root.join("profiles")).unwrap();
    fs::create_dir_all(root.join("evals/tasks")).unwrap();

    // Runtime-constructed credential and Unix home path so static repo scanners do not trip on test source.
    let fake_secret = format!("{}{}", "ghp_", "a".repeat(24));
    let fake_unix_home = format!("/{}/alice/repo", "Users");

    fs::write(
        root.join("skills/bad-skill/SKILL.md"),
        format!(
            "---\nname: bad-skill\ndescription: Missing trigger prefix.\nevals: none\n---\n\nToken: {fake_secret}\nPath: {fake_unix_home}\n"
        ),
    )
    .unwrap();

    fs::write(
        root.join("skills/old-skill/SKILL.md"),
        "---\nname: old-skill\ndescription: Use when testing deprecated assets.\nevals: none\n---\n",
    )
    .unwrap();

    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | ghost | skills/ghost | Use when phantom. | bogus | active |\n\
         | skill | bad-skill | skills/bad-skill | Missing trigger prefix. | claude | active |\n\
         | skill | old-skill | skills/old-skill | Use when testing deprecated assets. | codex | deprecated |\n",
    )
    .unwrap();

    fs::write(
        root.join("evals/tasks/bad-task.md"),
        "---\nasset: bogus/demo\n---\n\n## Prompt\n\nRun demo.\n\n## Pass criteria\n\n- Passes.\n",
    )
    .unwrap();

    fs::write(root.join(".env"), "API_KEY=placeholder\n").unwrap();
    fs::write(root.join("foo.local.json"), "{}\n").unwrap();
    fs::write(
        root.join("profiles/dep.json"),
        r#"{"description":"Selects deprecated skill","skills":["old-skill"],"agents":[],"mcp":[]}"#,
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let report = checks::run(&ws);

    assert!(!report.ok);
    for expected_rule in [
        "index",
        "harnesses",
        "skills",
        "secrets",
        "machine paths",
        "eval tasks",
        "env files",
        "local overrides",
        "status",
    ] {
        assert!(
            has_finding(&report, expected_rule, Severity::Problem),
            "expected Severity::Problem for rule \"{expected_rule}\", got details: {:?}",
            report.details
        );
    }

    let problem_details = report
        .details
        .iter()
        .filter(|Finding { severity, .. }| *severity == Severity::Problem)
        .count();
    assert_eq!(report.problems.len(), problem_details);
}

#[test]
fn check_does_not_require_pipeline_chain() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("skills/solo")).unwrap();
    fs::write(
        root.join("skills/solo/SKILL.md"),
        "---\nname: solo\ndescription: Use when running an isolated standalone workflow.\nevals: none\n---\n\n# Solo\n\nNo pipeline links here.\n",
    )
    .unwrap();

    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | solo | skills/solo | Use when running an isolated standalone workflow. | claude, codex | active |\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let report = checks::run(&ws);

    assert!(report.ok);
    assert!(
        report.problems.is_empty(),
        "unexpected problems: {:?}",
        report.problems
    );
    assert!(
        report.warnings.is_empty(),
        "unexpected warnings: {:?}",
        report.warnings
    );
    assert_eq!(report.assets, 1);
}

#[test]
fn check_covers_agents_mcp_plugins_profiles_cross_refs_eval_coverage_and_skips() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("skills/caller")).unwrap();
    fs::create_dir_all(root.join("skills/long-desc")).unwrap();
    fs::create_dir_all(root.join("agents")).unwrap();
    fs::create_dir_all(root.join("mcp/rust-mcp")).unwrap();
    fs::create_dir_all(root.join("mcp/node-mcp")).unwrap();
    fs::create_dir_all(root.join("plugins/pack-a")).unwrap();
    fs::create_dir_all(root.join("profiles")).unwrap();
    fs::create_dir_all(root.join("evals/tasks")).unwrap();
    fs::create_dir_all(root.join("evals/results")).unwrap();
    fs::create_dir_all(root.join("notes")).unwrap();
    // Ignored directories should never trigger secrets or machine paths.
    fs::create_dir_all(root.join("target/debug")).unwrap();
    fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    fs::create_dir_all(root.join(".superpowers")).unwrap();
    fs::create_dir_all(root.join("references")).unwrap();

    let fake_win_home = format!(r"C:\{}\bob\workspace", "Users");
    let fake_ignored_secret = format!("{}{}", "sk-", "B".repeat(24));
    fs::write(
        root.join("notes/readme.txt"),
        format!("Path: {fake_win_home}\n"),
    )
    .unwrap();
    fs::write(
        root.join("target/debug/out.rs"),
        format!("const S: &str = \"{fake_ignored_secret}\";\n"),
    )
    .unwrap();
    fs::write(
        root.join("node_modules/pkg/index.js"),
        format!("const S = \"{fake_ignored_secret}\";\n"),
    )
    .unwrap();
    fs::write(
        root.join(".superpowers/trace.md"),
        format!("{fake_win_home}\n"),
    )
    .unwrap();
    fs::write(
        root.join("references/ref.md"),
        format!("{fake_ignored_secret}\n"),
    )
    .unwrap();

    // Skill with dangling cross-reference and no eval coverage
    fs::write(
        root.join("skills/caller/SKILL.md"),
        "---\nname: caller\ndescription: Use when testing cross references.\n---\nSee skills/missing-target.\n",
    )
    .unwrap();

    // Skill with >1024 char description (Warning) and waiver
    let long_desc = format!("Use when {}", "x".repeat(1030));
    fs::write(
        root.join("skills/long-desc/SKILL.md"),
        format!("---\nname: long-desc\ndescription: {long_desc}\nevals: none\n---\n"),
    )
    .unwrap();

    // Agent with mismatched frontmatter name
    fs::write(
        root.join("agents/auditor.md"),
        "---\nname: wrong-name\ndescription: Use when auditing.\nevals: none\n---\n",
    )
    .unwrap();

    // Rust Cargo.toml MCP (valid Cargo.toml, missing README.md warning)
    fs::write(
        root.join("mcp/rust-mcp/Cargo.toml"),
        "[package]\nname = \"rust-mcp\"\nversion = \"0.1.0\"\ndescription = \"Rust MCP server\"\n",
    )
    .unwrap();

    // Node package.json MCP (missing version problem, missing scripts.build warning, missing README.md warning)
    fs::write(
        root.join("mcp/node-mcp/package.json"),
        r#"{"name":"node-mcp","description":"Node MCP server"}"#,
    )
    .unwrap();

    // Plugin with invalid listed asset, mismatched name, and unknown harness
    fs::write(
        root.join("plugins/pack-a/plugin.json"),
        r#"{"name":"other","version":"0.1.0","harnesses":["unknown"],"skills":["skills/no-such-skill"]}"#,
    )
    .unwrap();

    // Profile with missing description (Warning) and unknown skill (Problem)
    fs::write(
        root.join("profiles/no-desc.json"),
        r#"{"skills":["no-such-skill"],"agents":[],"mcp":[]}"#,
    )
    .unwrap();

    // Eval task missing sections and valid task lacking result
    fs::write(
        root.join("evals/tasks/caller-check.md"),
        "---\nasset: skills/caller\n---\n\nOnly body.\n",
    )
    .unwrap();

    // Eval result with placeholder model & missing harness
    fs::write(
        root.join("evals/results/caller-check-2026-12-07.md"),
        "---\ntask: caller-check\nasset: skills/caller\nmodel: <fill-me>\n---\n",
    )
    .unwrap();

    fs::write(
        root.join("INDEX.md"),
        format!(
            "| Type | Name | Path | What it's for | Harnesses | Status |\n\
             | --- | --- | --- | --- | --- | --- |\n\
             | skill | caller | skills/caller | Use when testing cross references. | claude | active |\n\
             | skill | long-desc | skills/long-desc | {long_desc} | claude | active |\n\
             | agent | auditor | agents/auditor.md | Use when auditing. | codex | bogus_status |\n\
             | mcp | rust-mcp | mcp/rust-mcp | Rust MCP server | — | active |\n\
             | mcp | node-mcp | mcp/node-mcp | Node MCP server | — | active |\n\
             | plugin | pack-a | plugins/pack-a | Pack A | cursor | active |\n"
        ),
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let report = checks::run(&ws);

    assert!(!report.ok);
    assert!(has_finding(&report, "agents", Severity::Problem));
    assert!(has_finding(&report, "status", Severity::Problem));
    assert!(has_finding(&report, "mcp", Severity::Problem));
    assert!(has_finding(&report, "mcp", Severity::Warning));
    assert!(has_finding(&report, "plugins", Severity::Problem));
    assert!(has_finding(&report, "harnesses", Severity::Problem));
    assert!(has_finding(&report, "profiles", Severity::Warning));
    assert!(has_finding(&report, "profiles", Severity::Problem));
    assert!(has_finding(&report, "cross-references", Severity::Problem));
    assert!(has_finding(&report, "eval tasks", Severity::Problem));
    assert!(has_finding(&report, "eval evidence", Severity::Problem));
    assert!(has_finding(&report, "skills", Severity::Warning));
    assert!(has_finding(&report, "machine paths", Severity::Problem));
    // Secrets only existed in skipped directories (`target/`, `node_modules/`, `references/`), not in shipped files
    assert!(!has_finding(&report, "secrets", Severity::Problem));
    // `caller` has both a task and a result, `long-desc` and `auditor` have `evals: none`
    assert!(!has_finding(&report, "eval coverage", Severity::Problem));
}

#[test]
fn check_flags_missing_eval_coverage_and_emits_pending_result_note() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join("skills/uncovered")).unwrap();
    fs::create_dir_all(root.join("skills/pending-task")).unwrap();
    fs::create_dir_all(root.join("evals/tasks")).unwrap();

    fs::write(
        root.join("skills/uncovered/SKILL.md"),
        "---\nname: uncovered\ndescription: Use when testing coverage.\n---\n",
    )
    .unwrap();
    fs::write(
        root.join("skills/pending-task/SKILL.md"),
        "---\nname: pending-task\ndescription: Use when testing pending eval task.\n---\n",
    )
    .unwrap();
    fs::write(
        root.join("evals/tasks/pending-task-run.md"),
        "---\nasset: skills/pending-task\n---\n\n## Prompt\n\nDo it.\n\n## Pass criteria\n\n- Works.\n",
    )
    .unwrap();
    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | uncovered | skills/uncovered | Use when testing coverage. | — | active |\n\
         | skill | pending-task | skills/pending-task | Use when testing pending eval task. | — | active |\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let report = checks::run(&ws);

    assert!(!report.ok);
    assert!(has_finding(&report, "eval coverage", Severity::Problem));
    assert_eq!(report.problems.len(), 1);
    assert!(report.problems[0].contains("skills/uncovered"));
    assert!(has_finding(&report, "eval evidence", Severity::Note));
    assert_eq!(report.notes.len(), 1);
}

#[test]
fn check_handles_hidden_workspace_root_missing_index_and_json_serialization() {
    let parent = tempfile::tempdir().unwrap();
    let hidden_ws = parent.path().join(".perac");
    fs::create_dir_all(hidden_ws.join("skills/valid")).unwrap();
    fs::write(
        hidden_ws.join("skills/valid/SKILL.md"),
        "---\nname: valid\ndescription: Use when validating hidden workspace root.\nevals: none\n---\n",
    )
    .unwrap();
    fs::write(hidden_ws.join("override.local.json"), "{}\n").unwrap();

    let ws = Workspace::open(hidden_ws).unwrap();
    let report = checks::run(&ws);

    assert!(!report.ok);
    assert!(has_finding(&report, "index", Severity::Problem));
    assert!(has_finding(&report, "local overrides", Severity::Problem));
    assert!(has_finding(&report, "skills", Severity::Problem));

    let json = serde_json::to_value(&report).expect("CheckReport should serialize to JSON");
    assert_eq!(json["ok"], serde_json::json!(false));
    assert_eq!(json["assets"], serde_json::json!(1));
    assert!(
        json["details"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["rule"] == "local overrides" && item["severity"] == "problem")
    );
}
