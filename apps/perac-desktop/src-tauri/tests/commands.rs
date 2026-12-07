use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;

use perac_core::checks;
use perac_core::evals::EvalVerdict;
use perac_core::harness::HarnessKind;
use perac_core::{AssetType, IndexTable, Profile, Status, Workspace};
use perac_desktop::commands::{
    WorkspaceStatus, apply_prune_with_roots, build_editor_invocation, get_overview_core,
    get_settings_core, get_usage_and_prune_with_roots, get_workspace_status_core,
    import_skill_core, init_workspace_core, list_catalogue_core, list_eval_suite_core,
    list_ollama_models_core, override_eval_verdict_core, repair_harnesses_with_bases,
    resolve_editor_path_core, run_eval_core, run_route_core, save_settings_core,
    select_workspace_core, set_asset_status_core, set_profile_membership_core,
    sync_harnesses_with_bases,
};
use perac_desktop::state::{AppSettings, AppState};

fn make_test_state(temp_root: &std::path::Path, ws_path: PathBuf) -> AppState {
    let settings_path = temp_root.join("config").join("settings.json");
    let settings = AppSettings {
        workspace_path: ws_path,
        ..AppSettings::default()
    };
    AppState::with_settings_path(settings_path, settings)
}

#[test]
fn uninitialized_workspace_reports_onboarding_state_and_init_starter_populates_it() {
    let dir = tempfile::tempdir().unwrap();
    let missing_ws = dir.path().join("fresh-perac");
    let state = make_test_state(dir.path(), missing_ws.clone());

    assert_eq!(
        get_workspace_status_core(&state),
        WorkspaceStatus::Uninitialized {
            suggested_path: missing_ws.to_string_lossy().into_owned(),
        }
    );

    let status = init_workspace_core(&state, &missing_ws.to_string_lossy(), true)
        .expect("init_workspace_core with starter should succeed");
    assert_eq!(
        status,
        WorkspaceStatus::Ready {
            path: missing_ws.to_string_lossy().into_owned(),
        }
    );
    assert_eq!(get_workspace_status_core(&state), status);

    let ws = Workspace::open(missing_ws.clone()).unwrap();
    let report = checks::run(&ws);
    assert!(
        report.ok,
        "starter workspace checks should pass, got problems: {:?}",
        report.problems
    );
    assert!(report.problems.is_empty());

    // Selecting missing path fails; selecting initialized workspace succeeds.
    assert!(
        select_workspace_core(&state, &dir.path().join("does-not-exist").to_string_lossy())
            .is_err()
    );
    let selected = select_workspace_core(&state, &missing_ws.to_string_lossy()).unwrap();
    assert!(matches!(selected, WorkspaceStatus::Ready { .. }));
}

#[test]
fn open_in_editor_rejects_escape_and_builds_safe_argv_for_paths_with_spaces() {
    let dir = tempfile::tempdir().unwrap();
    let ws_root = dir.path().join("my workspace");
    let state = make_test_state(dir.path(), ws_root.clone());
    init_workspace_core(&state, &ws_root.to_string_lossy(), true).unwrap();

    // Path traversal outside workspace must fail.
    assert!(resolve_editor_path_core(&state, "../outside.md").is_err());
    assert!(resolve_editor_path_core(&state, r"..\..\outside.md").is_err());

    let confined = resolve_editor_path_core(&state, "skills/code-review/SKILL.md")
        .expect("valid skill path should confine cleanly");
    assert!(confined.is_file());
    assert!(confined.to_string_lossy().contains("my workspace"));

    let inv = build_editor_invocation(Some("code --wait"), &confined)
        .expect("non-empty $EDITOR should yield invocation");
    assert_eq!(inv.program, "code");
    assert_eq!(
        inv.args,
        vec![
            "--wait".to_string(),
            confined.to_string_lossy().into_owned(),
        ]
    );

    let quoted =
        build_editor_invocation(Some(r#""C:\Program Files\Editor\code.exe" -n"#), &confined)
            .expect("quoted $EDITOR path with spaces should parse cleanly");
    assert_eq!(quoted.program, r"C:\Program Files\Editor\code.exe");
    assert_eq!(
        quoted.args,
        vec!["-n".to_string(), confined.to_string_lossy().into_owned()]
    );

    assert!(build_editor_invocation(None, &confined).is_none());
    assert!(build_editor_invocation(Some("   "), &confined).is_none());
}

#[test]
fn set_profile_membership_and_import_skill_preserve_index_consistency() {
    let dir = tempfile::tempdir().unwrap();
    let ws_root = dir.path().join("ws");
    let state = make_test_state(dir.path(), ws_root.clone());
    init_workspace_core(&state, &ws_root.to_string_lossy(), true).unwrap();

    // Create a valid external skill directory fixture.
    let src_skill = dir.path().join("external-skill");
    fs::create_dir_all(src_skill.join("references")).unwrap();
    fs::write(
        src_skill.join("SKILL.md"),
        "---\nname: log-triage\ndescription: Use when triaging structured application crash logs.\nevals: none\n---\n\n# Log Triage\n\nInspect stack traces cleanly.\n",
    )
    .unwrap();
    fs::write(src_skill.join("references/guide.md"), "# Guide\n").unwrap();

    let imported_rel = import_skill_core(&state, &src_skill.to_string_lossy(), None)
        .expect("import_skill_core should succeed");
    assert_eq!(imported_rel, "skills/log-triage");
    assert!(ws_root.join("skills/log-triage/SKILL.md").is_file());
    assert!(
        ws_root
            .join("skills/log-triage/references/guide.md")
            .is_file()
    );

    let ws = Workspace::open(ws_root.clone()).unwrap();
    let table = IndexTable::load(&ws).unwrap();
    assert!(table.has_path("skills/log-triage"));
    let report = checks::run(&ws);
    assert!(
        report.ok,
        "workspace checks should pass after import, got: {:?}",
        report.problems
    );

    // Invalid skill import fails without polluting workspace.
    let bad_src = dir.path().join("bad-skill");
    fs::create_dir_all(&bad_src).unwrap();
    fs::write(bad_src.join("SKILL.md"), "missing frontmatter").unwrap();
    assert!(import_skill_core(&state, &bad_src.to_string_lossy(), Some("bad-skill")).is_err());
    assert!(!ws_root.join("skills/bad-skill").exists());

    // Toggle profile membership on and off via Profile::save.
    assert!(
        !Profile::load(&ws, "build")
            .unwrap()
            .skills
            .contains(&"log-triage".to_string())
    );
    set_profile_membership_core(&state, "build", AssetType::Skill, "log-triage", true)
        .expect("adding skill to build profile should succeed");
    assert!(
        Profile::load(&ws, "build")
            .unwrap()
            .skills
            .contains(&"log-triage".to_string())
    );
    set_profile_membership_core(&state, "build", AssetType::Skill, "log-triage", false)
        .expect("removing skill from build profile should succeed");
    assert!(
        !Profile::load(&ws, "build")
            .unwrap()
            .skills
            .contains(&"log-triage".to_string())
    );

    // Update status in INDEX.md cleanly.
    let changed = set_asset_status_core(&state, "skills/log-triage", Status::Trial).unwrap();
    assert!(changed);
    assert_eq!(
        IndexTable::load(&ws)
            .unwrap()
            .status_for("skills/log-triage"),
        Some(Status::Trial)
    );
    let unchanged = set_asset_status_core(&state, "skills/log-triage", Status::Trial).unwrap();
    assert!(!unchanged);
}

#[test]
fn mutation_guard_sets_and_clears_flag_via_drop() {
    let dir = tempfile::tempdir().unwrap();
    let state = make_test_state(dir.path(), dir.path().join("ws"));

    assert!(!state.is_mutating());
    {
        let _guard = state.begin_mutation();
        assert!(state.is_mutating());
        {
            let _nested = state.begin_mutation();
            assert!(state.is_mutating());
        }
        assert!(state.is_mutating());
    }
    assert!(!state.is_mutating());
}

#[test]
fn overview_catalogue_eval_route_usage_settings_and_camel_case_dtos_work() {
    let dir = tempfile::tempdir().unwrap();
    let ws_root = dir.path().join("ws");
    let state = make_test_state(dir.path(), ws_root.clone());
    init_workspace_core(&state, &ws_root.to_string_lossy(), true).unwrap();

    // Settings persistence round-trip.
    let mut updated = get_settings_core(&state);
    updated.budget_limit = Some(950);
    updated.stale_days = 45;
    let saved = save_settings_core(&state, updated).unwrap();
    assert_eq!(saved.budget_limit, Some(950));
    assert_eq!(saved.stale_days, 45);
    let settings_json =
        fs::read_to_string(dir.path().join("config").join("settings.json")).unwrap();
    assert!(settings_json.contains("workspacePath"));
    assert!(settings_json.contains("budgetLimit"));
    assert!(settings_json.contains("staleDays"));

    // Overview & Catalogue DTOs.
    let overview = get_overview_core(&state).unwrap();
    assert!(overview.checks.ok);
    assert!(overview.active_assets > 0);
    assert!(overview.total_tokens > 0);
    assert!(!overview.profile_budgets.is_empty());

    let catalogue = list_catalogue_core(&state).unwrap();
    assert!(!catalogue.assets.is_empty());
    assert!(catalogue.profiles.iter().any(|p| p.name == "build"));
    let cat_val = serde_json::to_value(&catalogue.assets[0]).unwrap();
    assert!(cat_val.get("assetType").is_some());

    // Status enum serialization of WorkspaceStatus uses camelCase fields.
    let uninit_val = serde_json::to_value(WorkspaceStatus::Uninitialized {
        suggested_path: "/tmp/perac".to_string(),
    })
    .unwrap();
    assert_eq!(uninit_val["kind"], "uninitialized");
    assert_eq!(uninit_val["suggestedPath"], "/tmp/perac");

    // Eval suite & offline lexical route & override.
    let suite = list_eval_suite_core(&state).unwrap();
    assert!(!suite.tasks.is_empty());
    assert!(!suite.results.is_empty());
    assert!(!suite.route_cases.is_empty());
    let suite_val = serde_json::to_value(&suite).unwrap();
    assert!(suite_val.get("taskProblems").is_some());
    assert!(suite_val.get("routeCases").is_some());

    let route_report = run_route_core(&state, None, 30).unwrap();
    assert_eq!(route_report.router, "lexical");
    assert!(route_report.total > 0);

    let overridden = override_eval_verdict_core(
        &state,
        "evals/results/librarian-find-2026-12-03.md",
        EvalVerdict::Narrow,
        Some("narrowed in desktop test"),
    )
    .unwrap();
    assert_eq!(overridden, "evals/results/librarian-find-2026-12-03.md");

    // Usage & zero-transcript prune guard with isolated empty transcript roots.
    let empty_claude = dir.path().join("empty-claude");
    let empty_codex = dir.path().join("empty-codex");
    fs::create_dir_all(&empty_claude).unwrap();
    fs::create_dir_all(&empty_codex).unwrap();
    let mut roots = BTreeMap::new();
    roots.insert(HarnessKind::Claude, empty_claude);
    roots.insert(HarnessKind::Codex, empty_codex);

    let usage_prune = get_usage_and_prune_with_roots(&state, 30, 90, roots.clone()).unwrap();
    assert_eq!(usage_prune.scan.files, 0);
    assert!(!usage_prune.cards.is_empty());
    assert!(apply_prune_with_roots(&state, 30, 90, roots).is_err());

    // Isolated harness sync dry-run vs apply sets mutation guard safely.
    let claude_base = dir.path().join("claude-home");
    let mut base_overrides = BTreeMap::new();
    base_overrides.insert(HarnessKind::Claude, claude_base.clone());
    let dry = sync_harnesses_with_bases(
        &state,
        Some(HarnessKind::Claude),
        Some("build".to_string()),
        false,
        base_overrides.clone(),
    )
    .unwrap();
    assert!(!dry.apply);
    assert!(!claude_base.exists());
    assert!(!state.is_mutating());

    let applied = sync_harnesses_with_bases(
        &state,
        Some(HarnessKind::Claude),
        Some("build".to_string()),
        true,
        base_overrides,
    )
    .unwrap();
    assert!(applied.apply);
    assert!(!state.is_mutating());
    assert!(claude_base.join("skills").exists());

    // Isolated Cursor repair regenerates drifted .mdc file cleanly (librarian supports all harnesses).
    let cursor_base = dir.path().join("cursor-home");
    let mut cursor_overrides = BTreeMap::new();
    cursor_overrides.insert(HarnessKind::Cursor, cursor_base.clone());
    fs::create_dir_all(cursor_base.join("rules")).unwrap();
    fs::write(cursor_base.join("rules/librarian.mdc"), "drifted").unwrap();
    let repaired =
        repair_harnesses_with_bases(&state, Some(HarnessKind::Cursor), true, cursor_overrides)
            .unwrap();
    assert!(!state.is_mutating());
    assert!(
        repaired
            .repairs
            .iter()
            .any(|item| item.applied && item.asset == "skills/librarian")
    );
    assert!(
        fs::read_to_string(cursor_base.join("rules/librarian.mdc"))
            .unwrap()
            .contains("alwaysApply: false")
    );

    // Input validation & mock Ollama tags listing via AppState.
    assert!(run_route_core(&state, None, 0).is_err());
    assert!(run_eval_core(&state, "librarian-find", "  ", None, 30).is_err());

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            let body = r#"{"models":[{"name":"qwen2.5:7b"},{"name":"llama3.2:latest"}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    let mut ollama_settings = get_settings_core(&state);
    ollama_settings.ollama_url = format!("http://{addr}/");
    save_settings_core(&state, ollama_settings).unwrap();
    let models = list_ollama_models_core(&state).unwrap();
    handle.join().unwrap();
    assert_eq!(models, vec!["llama3.2:latest", "qwen2.5:7b"]);
}
