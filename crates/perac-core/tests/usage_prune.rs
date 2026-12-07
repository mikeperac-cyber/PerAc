use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use chrono::DateTime;
use perac_core::harness::HarnessKind;
use perac_core::prune::{self, PruneCard, PruneVerdict};
use perac_core::usage::{self, UsageOptions, UsageRow, UsageScan, UsageSource};
use perac_core::{AssetType, IndexTable, Status, Workspace};

fn ts_ms(rfc3339: &str) -> i64 {
    DateTime::parse_from_rfc3339(rfc3339)
        .expect("valid RFC3339 timestamp")
        .timestamp_millis()
}

fn write_skill(root: &Path, name: &str) {
    fs::create_dir_all(root.join("skills").join(name)).unwrap();
    fs::write(
        root.join("skills").join(name).join("SKILL.md"),
        format!("---\nname: {name}\ndescription: Use when testing {name}.\nevals: none\n---\n\n# {name}\n"),
    )
    .unwrap();
}

fn write_agent(root: &Path, name: &str) {
    fs::create_dir_all(root.join("agents")).unwrap();
    fs::write(
        root.join("agents").join(format!("{name}.md")),
        format!("---\nname: {name}\ndescription: Use when testing {name}.\nevals: none\n---\n\n# {name}\n"),
    )
    .unwrap();
}

#[test]
fn scan_parses_claude_and_codex_escaped_json_and_enforces_per_line_days_cutoff() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ws_root = root.join("workspace");
    fs::create_dir_all(&ws_root).unwrap();

    write_skill(&ws_root, "simplify");
    write_skill(&ws_root, "release-notes");
    write_skill(&ws_root, "code-review");
    write_agent(&ws_root, "asset-auditor");

    let claude_root = root.join("claude_projects/proj-a");
    let codex_root = root.join("codex_sessions/2026/12");
    fs::create_dir_all(&claude_root).unwrap();
    fs::create_dir_all(&codex_root).unwrap();

    // Recent file containing both a current line, an old 2020 line, an unstructured prose mention,
    // and a legacy Skill(simplify) line.
    let claude_lines = [
        r#"{"timestamp":"2026-12-07T10:00:00Z","type":"assistant","message":{"content":[{"type":"tool_use","input":{"skill":"simplify"}}]}}"#,
        r#"{"timestamp":"2020-01-01T00:00:00Z","type":"assistant","message":{"content":[{"type":"tool_use","input":{"skill":"release-notes"}}]}}"#,
        r#"{"timestamp":"2026-12-07T11:00:00Z","skill":"simplify"}"#,
        r#"{"timestamp":"2026-12-07T11:30:00Z","type":"assistant","message":{"content":[{"type":"text","text":"Skill(simplify)"}]}}"#,
        "",
    ];
    fs::write(claude_root.join("session.jsonl"), claude_lines.join("\n")).unwrap();

    let codex_lines = [
        r#"{"created_at":"2026-12-07T09:00:00Z","type":"response_item","payload":{"type":"function_call","name":"skill","arguments":"{\"skill\":\"code-review\"}"}}"#,
        r#"{"created_at":"2026-12-07T09:15:00Z","type":"response_item","payload":{"type":"function_call","name":"Agent","arguments":"{\"subagent_type\":\"asset-auditor\"}"}}"#,
    ];
    fs::write(codex_root.join("rollout.jsonl"), codex_lines.join("\n")).unwrap();

    let ws = Workspace::open(ws_root).unwrap();
    let now_ms = ts_ms("2026-12-07T12:00:00Z");

    let mut roots = BTreeMap::new();
    roots.insert(HarnessKind::Claude, root.join("claude_projects"));
    roots.insert(HarnessKind::Codex, root.join("codex_sessions"));

    let scan_1d: UsageScan = usage::scan(
        &ws,
        &UsageOptions {
            days: 1,
            source: UsageSource::All,
            roots: roots.clone(),
            now_ms: Some(now_ms),
        },
    );

    assert_eq!(scan_1d.files, 2);
    assert_eq!(scan_1d.lines, 6);
    assert_eq!(
        scan_1d.unsupported_sources,
        vec![
            "cursor".to_string(),
            "gemini".to_string(),
            "opencode".to_string(),
            "windsurf".to_string(),
            "cline".to_string(),
            "copilot".to_string(),
        ]
    );

    fn find_row<'a>(
        scan: &'a UsageScan,
        asset_type: AssetType,
        name: &str,
    ) -> Option<&'a UsageRow> {
        scan.rows
            .iter()
            .find(|r| r.asset_type == asset_type && r.name == name)
    }

    assert_eq!(
        find_row(&scan_1d, AssetType::Skill, "simplify").map(|r| r.count),
        Some(2)
    );
    assert_eq!(
        find_row(&scan_1d, AssetType::Skill, "code-review").map(|r| r.count),
        Some(1)
    );
    assert_eq!(
        find_row(&scan_1d, AssetType::Agent, "asset-auditor").map(|r| r.count),
        Some(1)
    );
    assert!(
        find_row(&scan_1d, AssetType::Skill, "release-notes").is_none(),
        "old 2020 line must be excluded when days = 1 even though file mtime is today"
    );

    // Ensure no host transcript paths leak into UsageScan JSON.
    let serialized = serde_json::to_string(&scan_1d).unwrap();
    assert!(!serialized.contains("claude_projects"));
    assert!(!serialized.contains("codex_sessions"));
    assert!(!serialized.contains("session.jsonl"));

    let scan_all = usage::scan(
        &ws,
        &UsageOptions {
            days: 0,
            source: UsageSource::All,
            roots,
            now_ms: Some(now_ms),
        },
    );

    assert_eq!(
        find_row(&scan_all, AssetType::Skill, "release-notes").map(|r| r.count),
        Some(1)
    );
    assert_eq!(
        find_row(&scan_all, AssetType::Skill, "simplify").map(|r| r.count),
        Some(2)
    );
    assert_eq!(
        find_row(&scan_all, AssetType::Skill, "code-review").map(|r| r.count),
        Some(1)
    );
    assert_eq!(
        find_row(&scan_all, AssetType::Agent, "asset-auditor").map(|r| r.count),
        Some(1)
    );
}

#[test]
fn scan_handles_skill_and_agent_with_identical_name_without_shadowing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ws_root = root.join("workspace");
    fs::create_dir_all(&ws_root).unwrap();

    write_skill(&ws_root, "audit");
    write_agent(&ws_root, "audit");

    let claude_root = root.join("claude");
    fs::create_dir_all(&claude_root).unwrap();
    let lines = [
        r#"{"timestamp":"2026-12-07T10:00:00Z","type":"tool_use","input":{"skill":"audit"}}"#,
        r#"{"timestamp":"2026-12-07T10:05:00Z","type":"tool_use","input":{"subagent_type":"audit"}}"#,
        r#"{"timestamp":"2026-12-07T10:06:00Z","type":"tool_use","input":{"subagent_type":"audit"}}"#,
    ];
    fs::write(claude_root.join("both.jsonl"), lines.join("\n")).unwrap();

    let ws = Workspace::open(ws_root).unwrap();
    let mut roots = BTreeMap::new();
    roots.insert(HarnessKind::Claude, claude_root);

    let scan = usage::scan(
        &ws,
        &UsageOptions {
            days: 0,
            source: UsageSource::Claude,
            roots,
            now_ms: Some(ts_ms("2026-12-07T12:00:00Z")),
        },
    );

    assert!(scan.unsupported_sources.is_empty());
    assert_eq!(scan.rows.len(), 2);
    // Sorted by count descending: agent "audit" (2) then skill "audit" (1)
    assert_eq!(scan.rows[0].asset_type, AssetType::Agent);
    assert_eq!(scan.rows[0].name, "audit");
    assert_eq!(scan.rows[0].count, 2);
    assert_eq!(scan.rows[1].asset_type, AssetType::Skill);
    assert_eq!(scan.rows[1].name, "audit");
    assert_eq!(scan.rows[1].count, 1);
}

#[test]
fn prune_scorecard_is_read_only_until_apply() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ws_root = root.join("workspace");
    fs::create_dir_all(&ws_root).unwrap();

    write_skill(&ws_root, "used-skill");
    write_skill(&ws_root, "unused-no-eval");
    write_skill(&ws_root, "unused-with-eval");
    write_skill(&ws_root, "stale-no-eval");
    write_skill(&ws_root, "stale-with-eval");
    write_skill(&ws_root, "old-skill");
    write_agent(&ws_root, "unused-agent-eval");

    fs::create_dir_all(ws_root.join("evals/results")).unwrap();
    fs::write(
        ws_root.join("evals/results/unused-skill-2026-12-01.md"),
        "---\ntask: unused-skill\nasset: skills/unused-with-eval\nrecorded: 2026-12-01\nmodel: m\nharness: codex\n---\n\nResult.\n",
    )
    .unwrap();
    fs::write(
        ws_root.join("evals/results/stale-skill-2026-12-01.md"),
        "---\ntask: stale-skill\nasset: skills/stale-with-eval\nrecorded: 2026-12-01\nmodel: m\nharness: codex\n---\n\nResult.\n",
    )
    .unwrap();
    fs::write(
        ws_root.join("evals/results/agent-2026-12-01.md"),
        "---\ntask: agent\nasset: agents/unused-agent-eval\nrecorded: 2026-12-01\nmodel: m\nharness: codex\n---\n\nResult.\n",
    )
    .unwrap();

    let index_content = "\
| Type | Name | Path | What it's for | Harnesses | Status |
| ---- | ---- | ---- | ------------- | --------- | ------ |
| skill | used-skill | skills/used-skill | Use when used. | — | active |
| skill | unused-no-eval | skills/unused-no-eval | Use when unused. | — | active |
| skill | unused-with-eval | skills/unused-with-eval | Use when tested. | — | trial |
| skill | stale-no-eval | skills/stale-no-eval | Use when stale. | — | active |
| skill | stale-with-eval | skills/stale-with-eval | Use when stale tested. | — | active |
| skill | old-skill | skills/old-skill | Use when old. | — | deprecated |
| agent | unused-agent-eval | agents/unused-agent-eval.md | Use when agent tested. | — | active |
";
    fs::write(ws_root.join("INDEX.md"), index_content).unwrap();

    let claude_root = root.join("claude_logs");
    fs::create_dir_all(&claude_root).unwrap();
    let lines = [
        r#"{"timestamp":"2026-12-06T10:00:00Z","type":"tool_use","input":{"skill":"used-skill"}}"#,
        r#"{"timestamp":"2026-01-01T10:00:00Z","type":"tool_use","input":{"skill":"stale-no-eval"}}"#,
        r#"{"timestamp":"2026-01-01T10:00:00Z","type":"tool_use","input":{"skill":"stale-with-eval"}}"#,
    ];
    fs::write(claude_root.join("log.jsonl"), lines.join("\n")).unwrap();

    let ws = Workspace::open(ws_root.clone()).unwrap();
    let now_ms = ts_ms("2026-12-07T12:00:00Z");

    let mut roots = BTreeMap::new();
    roots.insert(HarnessKind::Claude, claude_root);
    let scan = usage::scan(
        &ws,
        &UsageOptions {
            days: 0,
            source: UsageSource::Claude,
            roots,
            now_ms: Some(now_ms),
        },
    );

    let cards: Vec<PruneCard> = prune::scorecard(&ws, &scan, 30, Some(now_ms));

    // Scorecard must be strictly read-only.
    let after_scorecard = fs::read_to_string(ws_root.join("INDEX.md")).unwrap();
    assert_eq!(after_scorecard, index_content);

    // Ensure no host transcript paths leak into PruneCard JSON.
    let cards_json = serde_json::to_string(&cards).unwrap();
    assert!(!cards_json.contains("claude_logs"));
    assert!(!cards_json.contains("log.jsonl"));

    let card_for = |path: &str| {
        cards
            .iter()
            .find(|c| c.path == path)
            .unwrap_or_else(|| panic!("missing card for {path}"))
    };

    assert_eq!(card_for("skills/used-skill").verdict, PruneVerdict::Keep);
    assert_eq!(
        card_for("skills/used-skill").last.as_deref(),
        Some("2026-12-06")
    );
    assert_eq!(card_for("skills/old-skill").verdict, PruneVerdict::Keep);
    assert_eq!(card_for("skills/old-skill").reason, "already deprecated");
    assert_eq!(
        card_for("skills/unused-no-eval").verdict,
        PruneVerdict::Deprecate
    );
    assert!(!card_for("skills/unused-no-eval").has_eval_result);
    assert_eq!(
        card_for("skills/unused-with-eval").verdict,
        PruneVerdict::Narrow
    );
    assert!(card_for("skills/unused-with-eval").has_eval_result);
    assert_eq!(
        card_for("agents/unused-agent-eval.md").verdict,
        PruneVerdict::Narrow
    );
    assert!(card_for("agents/unused-agent-eval.md").has_eval_result);
    assert_eq!(
        card_for("skills/stale-no-eval").verdict,
        PruneVerdict::Deprecate
    );
    assert_eq!(
        card_for("skills/stale-with-eval").verdict,
        PruneVerdict::Narrow
    );

    // Ordering: Deprecate first, then Narrow, then Keep, then by path ascending.
    let actual_order: Vec<(PruneVerdict, &str)> =
        cards.iter().map(|c| (c.verdict, c.path.as_str())).collect();
    assert_eq!(
        actual_order,
        vec![
            (PruneVerdict::Deprecate, "skills/stale-no-eval"),
            (PruneVerdict::Deprecate, "skills/unused-no-eval"),
            (PruneVerdict::Narrow, "agents/unused-agent-eval.md"),
            (PruneVerdict::Narrow, "skills/stale-with-eval"),
            (PruneVerdict::Narrow, "skills/unused-with-eval"),
            (PruneVerdict::Keep, "skills/old-skill"),
            (PruneVerdict::Keep, "skills/used-skill"),
        ]
    );

    let deprecated = prune::apply(&ws, &cards).unwrap();
    assert_eq!(
        deprecated,
        vec![
            "skills/stale-no-eval".to_string(),
            "skills/unused-no-eval".to_string(),
        ]
    );

    let updated_table = IndexTable::load(&ws).unwrap();
    assert_eq!(
        updated_table.status_for("skills/stale-no-eval"),
        Some(Status::Deprecated)
    );
    assert_eq!(
        updated_table.status_for("skills/unused-no-eval"),
        Some(Status::Deprecated)
    );
    assert_eq!(
        updated_table.status_for("skills/used-skill"),
        Some(Status::Active)
    );
    assert_eq!(
        updated_table.status_for("skills/unused-with-eval"),
        Some(Status::Trial)
    );

    // Calling apply a second time with the same cards should be a no-op.
    let second = prune::apply(&ws, &cards).unwrap();
    assert!(second.is_empty());
}

#[test]
fn usage_source_parsing_mtime_skip_override_and_timestamps() {
    assert_eq!(
        "claude".parse::<UsageSource>().unwrap(),
        UsageSource::Claude
    );
    assert_eq!("CODEX".parse::<UsageSource>().unwrap(), UsageSource::Codex);
    assert_eq!(
        "cursor".parse::<UsageSource>().unwrap(),
        UsageSource::Cursor
    );
    assert_eq!(
        "gemini".parse::<UsageSource>().unwrap(),
        UsageSource::Gemini
    );
    assert_eq!("all".parse::<UsageSource>().unwrap(), UsageSource::All);
    assert!("invalid".parse::<UsageSource>().is_err());
    assert_eq!(UsageSource::Cursor.to_string(), "cursor");

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ws_root = root.join("workspace");
    fs::create_dir_all(&ws_root).unwrap();
    write_skill(&ws_root, "demo");

    let cursor_root = root.join("cursor_logs");
    fs::create_dir_all(&cursor_root).unwrap();
    let lines = [
        r#"{"timestamp":"2026-12-01T00:00:00Z","type":"tool_use","input":{"skill":"demo"}}"#,
        r#"{"type":"tool_use","input":{"skill":"demo"}}"#,
        r#"{"timestamp":"2026-12-05T00:00:00Z","type":"tool_use","input":{"skill":"demo"}}"#,
    ];
    fs::write(cursor_root.join("override.jsonl"), lines.join("\n")).unwrap();

    let ws = Workspace::open(ws_root).unwrap();
    let mut roots = BTreeMap::new();
    roots.insert(HarnessKind::Cursor, cursor_root);

    // Overriding Cursor in opts.roots scans it and omits "cursor" from unsupported_sources.
    let scan = usage::scan(
        &ws,
        &UsageOptions {
            days: 0,
            source: UsageSource::Cursor,
            roots: roots.clone(),
            now_ms: Some(ts_ms("2026-12-07T12:00:00Z")),
        },
    );
    assert!(scan.unsupported_sources.is_empty());
    assert_eq!(scan.files, 1);
    assert_eq!(scan.lines, 3);
    assert_eq!(scan.rows.len(), 1);
    assert_eq!(scan.rows[0].count, 3);
    assert_eq!(scan.rows[0].first_ms, ts_ms("2026-12-01T00:00:00Z"));
    assert_eq!(scan.rows[0].last_ms, ts_ms("2026-12-05T00:00:00Z"));

    // stale_days == 0 keeps used assets regardless of age.
    let cards = prune::scorecard(&ws, &scan, 0, Some(ts_ms("2030-01-01T00:00:00Z")));
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].verdict, PruneVerdict::Keep);

    // File mtime pre-filter: with now_ms far in the future (100 days after real now),
    // the file's real mtime is older than cutoff, so its lines are skipped.
    let future_now = chrono::Utc::now().timestamp_millis() + 100 * 86_400_000;
    let skipped = usage::scan(
        &ws,
        &UsageOptions {
            days: 1,
            source: UsageSource::Cursor,
            roots,
            now_ms: Some(future_now),
        },
    );
    assert_eq!(skipped.files, 1);
    assert_eq!(skipped.lines, 0);
    assert!(skipped.rows.is_empty());
}

#[test]
fn usage_unused_and_deprecated_summaries_report_stale_and_retired_assets() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ws_root = root.join("workspace");
    fs::create_dir_all(&ws_root).unwrap();

    write_skill(&ws_root, "fresh");
    write_skill(&ws_root, "stale");
    write_skill(&ws_root, "retired");
    fs::write(
        ws_root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | fresh | skills/fresh | Use when fresh. | claude | active |\n\
         | skill | stale | skills/stale | Use when stale. | — | active |\n\
         | skill | retired | skills/retired | Use when retired. | — | deprecated |\n",
    )
    .unwrap();

    let claude_root = root.join("claude");
    fs::create_dir_all(&claude_root).unwrap();
    fs::write(
        claude_root.join("session.jsonl"),
        [
            r#"{"timestamp":"2026-12-06T10:00:00Z","type":"tool_use","input":{"skill":"fresh"}}"#,
            r#"{"timestamp":"2026-01-01T10:00:00Z","type":"tool_use","input":{"skill":"stale"}}"#,
            r#"{"timestamp":"2026-12-06T10:00:00Z","type":"tool_use","input":{"skill":"retired"}}"#,
        ]
        .join("\n"),
    )
    .unwrap();

    let ws = Workspace::open(ws_root).unwrap();
    let mut roots = BTreeMap::new();
    roots.insert(HarnessKind::Claude, claude_root);
    let now_ms = ts_ms("2026-12-07T12:00:00Z");
    let scan = usage::scan(
        &ws,
        &UsageOptions {
            days: 0,
            source: UsageSource::Claude,
            roots,
            now_ms: Some(now_ms),
        },
    );

    let unused_all = usage::unused_assets(&ws, &scan, 0, Some(now_ms));
    assert!(unused_all.is_empty());

    let unused_stale = usage::unused_assets(&ws, &scan, 30, Some(now_ms));
    assert_eq!(unused_stale.len(), 1);
    assert_eq!(unused_stale[0].name, "stale");
    assert_eq!(unused_stale[0].hits, 1);

    let deprecated = usage::deprecated_usage(&ws, &scan);
    assert_eq!(deprecated.len(), 1);
    assert_eq!(deprecated[0].asset, "skills/retired");
    assert_eq!(deprecated[0].hits, 1);

    // Zero-transcript safety guard in prune::apply_checked
    let empty_scan = UsageScan {
        files: 0,
        lines: 0,
        rows: Vec::new(),
        unsupported_sources: vec!["cursor".to_string()],
        guardrail_events: 0,
    };
    let cards = prune::scorecard(&ws, &empty_scan, 0, Some(now_ms));
    let before_index = fs::read_to_string(ws.confine("INDEX.md").unwrap()).unwrap();
    let err = prune::apply_checked(&ws, &empty_scan, &cards)
        .expect_err("apply_checked must refuse when scan.files == 0");
    assert!(err.to_string().contains("no transcripts found"));
    assert_eq!(
        fs::read_to_string(ws.confine("INDEX.md").unwrap()).unwrap(),
        before_index
    );

    let applied = prune::apply_checked(&ws, &scan, &cards).unwrap();
    assert!(!applied.is_empty());
}
