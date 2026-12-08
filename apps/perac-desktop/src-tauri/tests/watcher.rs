use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use perac_core::Workspace;
use perac_core::doctor::{self, DoctorOptions};
use perac_core::harness::HarnessKind;
use perac_core::starter;
use perac_core::sync::{self, SyncOptions};
use perac_desktop::state::{AppSettings, AppState};
use perac_desktop::watcher::{
    HEALTH_UPDATED_EVENT, HealthLevel, HealthSnapshot, NotificationGate, collect_watch_roots_with,
    compute_health_snapshot, evaluate_notification_step, is_relevant_path,
};

#[test]
fn mutation_quiet_window_persists_briefly_after_guard_drops() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::with_settings_path(
        dir.path().join("settings.json"),
        AppSettings {
            workspace_path: dir.path().join("ws"),
            ..AppSettings::default()
        },
    );

    assert!(!state.is_in_mutation_quiet_window(Duration::from_secs(2)));
    {
        let _guard = state.begin_mutation();
        assert!(state.is_mutating());
        assert!(state.is_in_mutation_quiet_window(Duration::from_secs(2)));
    }
    assert!(!state.is_mutating());
    assert!(state.is_in_mutation_quiet_window(Duration::from_secs(2)));
    assert!(!state.is_in_mutation_quiet_window(Duration::ZERO));
}

#[test]
fn notification_gate_suppresses_self_mutations_and_throttles_duplicate_alerts() {
    assert_eq!(HEALTH_UPDATED_EVENT, "perac://health-updated");

    let mut gate = NotificationGate::new(Duration::from_secs(60));
    let t0 = Instant::now();

    let drift = HealthSnapshot {
        level: HealthLevel::Drift,
        problems: 0,
        drifted_or_dangling: 1,
        over_budget: false,
        summary: "1 link drifted/dangling".to_string(),
    };
    let error = HealthSnapshot {
        level: HealthLevel::Error,
        problems: 2,
        drifted_or_dangling: 0,
        over_budget: false,
        summary: "2 check problem(s)".to_string(),
    };
    let ok = HealthSnapshot {
        level: HealthLevel::Ok,
        problems: 0,
        drifted_or_dangling: 0,
        over_budget: false,
        summary: "All harnesses healthy".to_string(),
    };

    // CamelCase + lowercase serialization check for frontend event payloads.
    let json = serde_json::to_value(&drift).expect("HealthSnapshot should serialize");
    assert_eq!(json["level"], "drift");
    assert_eq!(json["driftedOrDangling"], 1);
    assert_eq!(json["overBudget"], false);

    // 1. Self-triggered mutations suppress notifications completely.
    assert!(!gate.should_notify(&drift, true, t0));

    // 2. First Drift notifies; duplicate 10s later is throttled; Drift -> Error escalates immediately.
    assert!(gate.should_notify(&drift, false, t0 + Duration::from_secs(1)));
    assert!(!gate.should_notify(&drift, false, t0 + Duration::from_secs(11)));
    assert!(gate.should_notify(&error, false, t0 + Duration::from_secs(16)));
    assert!(!gate.should_notify(&error, false, t0 + Duration::from_secs(21)));

    // 3. Recovery to Ok never notifies and resets deduplication state.
    assert!(!gate.should_notify(&ok, false, t0 + Duration::from_secs(25)));
    assert!(gate.should_notify(&drift, false, t0 + Duration::from_secs(30)));

    // 4. Duplicate within cooldown is throttled, then notifies once cooldown (>= 60s) elapses.
    assert!(!gate.should_notify(&drift, false, t0 + Duration::from_secs(89)));
    assert!(gate.should_notify(&drift, false, t0 + Duration::from_secs(90)));

    // 5. Recovery to Ok resets dedup state even while a post-mutation quiet window is active.
    assert!(!gate.should_notify(&ok, true, t0 + Duration::from_secs(91)));
    assert!(gate.should_notify(&drift, false, t0 + Duration::from_secs(92)));
}

#[test]
fn compute_health_snapshot_classifies_ok_drift_and_error_states() {
    let dir = tempfile::tempdir().unwrap();
    let ws_root = dir.path().join("ws");
    let (ws, _) = starter::init_workspace_detailed(&ws_root, true)
        .expect("starter workspace initialization should succeed");

    let mut base_overrides = BTreeMap::new();
    for kind in HarnessKind::ALL {
        let base = dir.path().join(format!("harness-{}", kind.as_str()));
        fs::create_dir_all(&base).unwrap();
        base_overrides.insert(kind, base);
    }

    sync::plan_and_apply(
        &ws,
        &SyncOptions {
            base_overrides: base_overrides.clone(),
            apply: true,
            ..SyncOptions::default()
        },
    )
    .expect("initial harness sync should succeed");

    let settings = AppSettings {
        workspace_path: ws_root.clone(),
        budget_limit: Some(10_000),
        ..AppSettings::default()
    };

    // 1. Clean workspace + synced harnesses + generous budget -> Ok.
    let ok_snap = compute_health_snapshot(&ws, &settings, base_overrides.clone());
    assert_eq!(ok_snap.level, HealthLevel::Ok);
    assert_eq!(ok_snap.problems, 0);
    assert_eq!(ok_snap.drifted_or_dangling, 0);
    assert!(!ok_snap.over_budget);

    // 2. Drifted Cursor .mdc -> Drift with drifted_or_dangling == 1.
    let cursor_rule = base_overrides[&HarnessKind::Cursor]
        .join("rules")
        .join("librarian.mdc");
    fs::write(&cursor_rule, "drifted rule content\n").unwrap();

    let drift_snap = compute_health_snapshot(&ws, &settings, base_overrides.clone());
    assert_eq!(drift_snap.level, HealthLevel::Drift);
    assert_eq!(drift_snap.drifted_or_dangling, 1);
    assert_eq!(drift_snap.problems, 0);

    // Repair Cursor rule back to clean state before testing tight budget.
    doctor::audit(
        &ws,
        &DoctorOptions {
            targets: vec![HarnessKind::Cursor],
            base_overrides: base_overrides.clone(),
            fix: true,
            apply: true,
            ..DoctorOptions::default()
        },
    )
    .expect("cursor repair should succeed");

    // 3. Tight budget limit on clean links -> Drift with over_budget == true.
    let tight_settings = AppSettings {
        budget_limit: Some(10),
        ..settings.clone()
    };
    let budget_snap = compute_health_snapshot(&ws, &tight_settings, base_overrides.clone());
    assert_eq!(budget_snap.level, HealthLevel::Drift);
    assert!(budget_snap.over_budget);
    assert_eq!(budget_snap.drifted_or_dangling, 0);
    assert_eq!(budget_snap.problems, 0);

    // 3b. Invalid MCP config (non-drift doctor error) -> Error even when links and checks are clean.
    let broken_mcp = base_overrides[&HarnessKind::Cursor].join("mcp.json");
    fs::write(&broken_mcp, "{ not valid json").unwrap();
    let mcp_err_snap = compute_health_snapshot(&ws, &settings, base_overrides.clone());
    assert_eq!(mcp_err_snap.level, HealthLevel::Error);
    assert_eq!(mcp_err_snap.problems, 0);
    assert_eq!(mcp_err_snap.drifted_or_dangling, 0);
    fs::remove_file(&broken_mcp).unwrap();

    // 4. Broken INDEX.md row -> Error with problems > 0.
    let index_path = ws.confine("INDEX.md").unwrap();
    let mut index_text = fs::read_to_string(&index_path).unwrap();
    index_text.push_str(
        "| skill | missing-skill | skills/missing-skill | Use when testing broken index rows. | claude | active |\n",
    );
    fs::write(&index_path, index_text).unwrap();

    let reopened = Workspace::open(ws_root).unwrap();
    let err_snap = compute_health_snapshot(&reopened, &settings, base_overrides);
    assert_eq!(err_snap.level, HealthLevel::Error);
    assert!(err_snap.problems > 0);
}

#[test]
fn evaluate_notification_step_suppresses_slow_refresh_and_mid_refresh_mutations() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::with_settings_path(
        dir.path().join("settings.json"),
        AppSettings {
            workspace_path: dir.path().join("ws"),
            ..AppSettings::default()
        },
    );
    let mut gate = NotificationGate::new(Duration::from_secs(60));
    let drift = HealthSnapshot {
        level: HealthLevel::Drift,
        problems: 0,
        drifted_or_dangling: 1,
        over_budget: false,
        summary: "1 link drifted/dangling".to_string(),
    };
    let quiet_window = Duration::from_millis(40);

    // 1. Quiet window active before refresh_health, then expires while refresh_health runs -> still suppressed!
    {
        let _guard = state.begin_mutation();
    }
    assert!(state.is_in_mutation_quiet_window(quiet_window));

    let (_, should_notify_slow) =
        evaluate_notification_step(&state, &mut gate, quiet_window, || {
            std::thread::sleep(Duration::from_millis(80));
            Some(drift.clone())
        })
        .expect("snapshot should be returned");
    assert!(
        !state.is_in_mutation_quiet_window(quiet_window),
        "quiet window should have expired during the simulated slow refresh"
    );
    assert!(
        !should_notify_slow,
        "notification must remain suppressed when quiet window was active before slow refresh"
    );

    // 2. Mutation starts during refresh_health -> also suppressed by post-refresh check.
    let (_, should_notify_mid) =
        evaluate_notification_step(&state, &mut gate, quiet_window, || {
            let _guard = state.begin_mutation();
            Some(drift.clone())
        })
        .expect("snapshot should be returned");
    assert!(
        !should_notify_mid,
        "notification must be suppressed when a mutation occurred during refresh"
    );

    // 3. After quiet window fully expires with no before/after mutation -> notifies normally.
    std::thread::sleep(Duration::from_millis(80));
    let (_, should_notify_clean) =
        evaluate_notification_step(&state, &mut gate, quiet_window, || Some(drift.clone()))
            .expect("snapshot should be returned");
    assert!(
        should_notify_clean,
        "notification should fire once quiet window has elapsed before and after refresh"
    );
}

#[test]
fn is_relevant_path_ignores_ancestor_target_dir_and_filters_perac_evolution() {
    let dir = tempfile::tempdir().unwrap();
    let ws_root = dir.path().join("target").join("node_modules").join("ws");
    fs::create_dir_all(&ws_root).unwrap();
    let roots = BTreeSet::from([ws_root.clone()]);

    // Workspace files inside ancestor `target/` or `node_modules/` remain relevant.
    assert!(is_relevant_path(
        &ws_root.join("skills/code-review/SKILL.md"),
        &roots
    ));
    assert!(is_relevant_path(&ws_root.join("INDEX.md"), &roots));
    assert!(is_relevant_path(&ws_root.join(".git/config"), &roots));

    // Ignored components inside the workspace itself are filtered out.
    assert!(!is_relevant_path(
        &ws_root.join("target/debug/perac"),
        &roots
    ));
    assert!(!is_relevant_path(
        &ws_root.join("mcp/srv/node_modules/pkg/index.js"),
        &roots
    ));
    assert!(!is_relevant_path(
        &ws_root.join(".superpowers/brainstorm/index.html"),
        &roots
    ));
    assert!(!is_relevant_path(
        &ws_root.join(".perac-evolution/evo-20261207-0001.json"),
        &roots
    ));
    assert!(!is_relevant_path(
        &ws_root.join(".git/objects/aa/bb"),
        &roots
    ));
    assert!(!is_relevant_path(&ws_root.join(".git"), &roots));

    // Verbatim Windows UNC prefix on a watched root still strips cleanly.
    let verbatim_skill = PathBuf::from(format!(
        r"\\?\{}",
        ws_root.join("skills/code-review/SKILL.md").display()
    ));
    if cfg!(windows) {
        assert!(is_relevant_path(&verbatim_skill, &roots));
    }
}

#[test]
fn collect_watch_roots_includes_existing_eight_harness_roots_and_telemetry_dir() {
    let dir = tempfile::tempdir().unwrap();
    let ws_root = dir.path().join("ws");
    fs::create_dir_all(&ws_root).unwrap();

    // Create only 3 of the 8 harness roots (including new v4 harnesses).
    let claude_root = dir.path().join(".claude");
    let opencode_root = dir.path().join(".config/opencode");
    let copilot_root = dir.path().join(".copilot");
    let absent_windsurf = dir.path().join(".codeium/windsurf");
    let absent_cline = dir.path().join(".cline");
    fs::create_dir_all(&claude_root).unwrap();
    fs::create_dir_all(&opencode_root).unwrap();
    fs::create_dir_all(&copilot_root).unwrap();

    let candidates = vec![
        claude_root.clone(),
        dir.path().join(".codex"),
        dir.path().join(".cursor"),
        dir.path().join(".gemini"),
        opencode_root.clone(),
        absent_windsurf.clone(),
        absent_cline.clone(),
        copilot_root.clone(),
    ];

    // Before `.perac-telemetry` exists, only ws_root + existing harness roots are returned.
    let initial = collect_watch_roots_with(&ws_root, candidates.clone());
    assert!(initial.contains(&ws_root));
    assert!(initial.contains(&claude_root));
    assert!(initial.contains(&opencode_root));
    assert!(initial.contains(&copilot_root));
    assert!(!initial.contains(&absent_windsurf));
    assert!(!initial.contains(&absent_cline));
    assert!(!initial.contains(&ws_root.join(".perac-telemetry")));

    // Once `.perac-telemetry` exists, it is included and events.jsonl triggers is_relevant_path.
    let telemetry_dir = ws_root.join(".perac-telemetry");
    fs::create_dir_all(&telemetry_dir).unwrap();
    let with_telemetry = collect_watch_roots_with(&ws_root, candidates);
    assert!(with_telemetry.contains(&telemetry_dir));
    assert!(is_relevant_path(
        &telemetry_dir.join("events.jsonl"),
        &with_telemetry
    ));
    assert!(!is_relevant_path(
        &ws_root.join(".perac-history/snapshots.jsonl"),
        &with_telemetry
    ));
}
