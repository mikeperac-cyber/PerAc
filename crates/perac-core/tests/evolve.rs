use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{Duration, Utc};
use perac_core::evolve::{self, GapMineOptions, ProposalKind, ProposeOptions};
use perac_core::harness::HarnessKind;
use perac_core::provider::{GenerateRequest, LlmProvider};
use perac_core::usage::UsageSource;
use perac_core::{Catalog, PeracError, Workspace, budget, checks, evals, route};

type Responder = Box<dyn Fn(&GenerateRequest) -> Result<String, PeracError> + Send + Sync>;

struct StubProvider {
    name: String,
    models: Vec<String>,
    recorded: Arc<Mutex<Vec<GenerateRequest>>>,
    responder: Responder,
}

impl StubProvider {
    fn new<F>(responder: F) -> Self
    where
        F: Fn(&GenerateRequest) -> Result<String, PeracError> + Send + Sync + 'static,
    {
        Self {
            name: "stub".to_string(),
            models: vec!["qwen2.5:7b".to_string()],
            recorded: Arc::new(Mutex::new(Vec::new())),
            responder: Box::new(responder),
        }
    }

    fn requests(&self) -> Vec<GenerateRequest> {
        self.recorded.lock().expect("mutex poisoned").clone()
    }
}

impl LlmProvider for StubProvider {
    fn name(&self) -> &str {
        &self.name
    }

    fn list_models(&self) -> Result<Vec<String>, PeracError> {
        Ok(self.models.clone())
    }

    fn generate(&self, req: &GenerateRequest) -> Result<String, PeracError> {
        self.recorded
            .lock()
            .expect("mutex poisoned")
            .push(req.clone());
        (self.responder)(req)
    }
}

fn write_skill(root: &Path, name: &str, description: &str, waiver: bool, body: &str) {
    fs::create_dir_all(root.join("skills").join(name)).unwrap();
    let eval_line = if waiver { "evals: none\n" } else { "" };
    fs::write(
        root.join("skills").join(name).join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {description}\n{eval_line}---\n\n{body}\n"),
    )
    .unwrap();
}

#[test]
fn mine_gaps_clusters_uncovered_claude_and_codex_prompts_and_ignores_covered() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ws_root = root.join("workspace");
    fs::create_dir_all(&ws_root).unwrap();

    write_skill(
        &ws_root,
        "code-review",
        "Use when reviewing a diff, branch or pull request before merge — find correctness, security and design problems.",
        true,
        "# Code Review\n\nInspect diffs and pull requests.",
    );
    // Add an existing asset matching a fallback name to verify collision-free suggested_name.
    write_skill(
        &ws_root,
        "migrate-schema",
        "Use when migrating legacy SQLite tables.",
        true,
        "# Migrate Schema\n\nSQLite migration helper.",
    );
    fs::write(
        ws_root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | ---- | ---- | ---- | ------------- | --------- | ------ |\n\
         | skill | code-review | skills/code-review | Use when reviewing a diff, branch or pull request before merge — find correctness, security and design problems. | — | active |\n\
         | skill | migrate-schema | skills/migrate-schema | Use when migrating legacy SQLite tables. | — | active |\n",
    )
    .unwrap();

    let claude_dir = root.join("claude_projects/proj");
    let codex_dir = root.join("codex_sessions/2026/12");
    fs::create_dir_all(&claude_dir).unwrap();
    fs::create_dir_all(&codex_dir).unwrap();

    let recent = Utc::now().to_rfc3339();
    let stale = (Utc::now() - Duration::days(200)).to_rfc3339();

    let claude_lines = [
        // 2 uncovered Claude user prompts (1 string, 1 text block with inline system-reminder)
        serde_json::json!({
            "type": "user",
            "timestamp": recent,
            "message": { "role": "user", "content": "benchmark postgres query plan" }
        })
        .to_string(),
        serde_json::json!({
            "type": "user",
            "timestamp": recent,
            "message": {
                "role": "user",
                "content": [
                    { "type": "text", "text": "<system-reminder>internal context</system-reminder> benchmark postgres query plan for joins" }
                ]
            }
        })
        .to_string(),
        // Covered prompts (3x -> should NOT appear in gaps)
        serde_json::json!({
            "type": "user",
            "timestamp": recent,
            "message": { "role": "user", "content": "review this pull request diff" }
        })
        .to_string(),
        serde_json::json!({
            "type": "user",
            "timestamp": recent,
            "message": { "role": "user", "content": "review this pull request diff carefully" }
        })
        .to_string(),
        // Ignored noise: tool_result, pure system-reminder, short <12 chars, slash command, stale date
        serde_json::json!({
            "type": "user",
            "timestamp": recent,
            "message": {
                "role": "user",
                "content": [{ "type": "tool_result", "tool_use_id": "t1", "content": "benchmark postgres query plan" }]
            }
        })
        .to_string(),
        serde_json::json!({
            "type": "user",
            "timestamp": recent,
            "message": { "role": "user", "content": "<system-reminder>benchmark postgres query plan</system-reminder>" }
        })
        .to_string(),
        serde_json::json!({
            "type": "user",
            "timestamp": recent,
            "message": { "role": "user", "content": "too short" }
        })
        .to_string(),
        serde_json::json!({
            "type": "user",
            "timestamp": recent,
            "message": { "role": "user", "content": "/compact benchmark postgres" }
        })
        .to_string(),
        serde_json::json!({
            "type": "user",
            "timestamp": stale,
            "message": { "role": "user", "content": "analyze stale heap dump snapshot" }
        })
        .to_string(),
    ];
    fs::write(claude_dir.join("session.jsonl"), claude_lines.join("\n")).unwrap();

    let codex_lines = [
        // 2 more uncovered Codex user prompts (role == "user" and payload.role == "user")
        serde_json::json!({
            "type": "message",
            "created_at": recent,
            "role": "user",
            "content": "benchmark postgres query plan latency"
        })
        .to_string(),
        serde_json::json!({
            "type": "message",
            "created_at": recent,
            "payload": {
                "role": "user",
                "content": [{ "type": "input_text", "text": "benchmark postgres query plan slow index" }]
            }
        })
        .to_string(),
        // 1 more covered prompt in Codex
        serde_json::json!({
            "type": "message",
            "created_at": recent,
            "role": "user",
            "content": "review this pull request diff before merge"
        })
        .to_string(),
    ];
    fs::write(codex_dir.join("rollout.jsonl"), codex_lines.join("\n")).unwrap();

    let ws = Workspace::open(ws_root).unwrap();
    let mut roots = BTreeMap::new();
    roots.insert(HarnessKind::Claude, root.join("claude_projects"));
    roots.insert(HarnessKind::Codex, root.join("codex_sessions"));

    let report = evolve::mine_gaps(
        &ws,
        &GapMineOptions {
            source: UsageSource::All,
            roots,
            min_count: 3,
            max_gaps: 10,
            days: 90,
        },
    );

    assert_eq!(report.scanned_files, 2);
    // 4 uncovered + 3 covered = 7 real extracted prompts (noise & stale excluded)
    assert_eq!(report.extracted_prompts, 7);
    assert_eq!(report.gaps.len(), 1, "gaps: {:?}", report.gaps);

    let gap = &report.gaps[0];
    assert_eq!(gap.occurrences, 4);
    assert!(gap.nearest_score < 0.45);
    assert!(Catalog::is_valid_name(&gap.suggested_name));
    assert_ne!(gap.suggested_name, "code-review");
    assert_ne!(gap.suggested_name, "migrate-schema");
    assert!(gap.suggested_description.starts_with("Use when "));
    assert!(!gap.sample_prompts.is_empty());
    assert!(
        gap.sample_prompts
            .iter()
            .all(|s| !s.contains("<system-reminder>"))
    );
}

#[test]
fn propose_detects_collision_and_routing_miss_and_proves_improvement_offline_and_with_provider() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Two colliding skills (`similarity >= 0.5`) with distinct body domains + missed route cases.
    write_skill(
        root,
        "auth-audit",
        "Use when reviewing API handlers for security issues.",
        true,
        "# Auth Audit\n\n## JWT & OAuth Scopes\n\nInspect JWT signing keys, OAuth scopes, and session cookies.",
    );
    write_skill(
        root,
        "query-audit",
        "Use when reviewing API handlers for performance issues.",
        true,
        "# Query Audit\n\n## Slow SQL & Flamegraphs\n\nInspect N+1 database queries, indexes, and flamegraphs.",
    );
    // Active skill with no eval task and no route case.
    write_skill(
        root,
        "changelog-gen",
        "Use when generating release changelogs from merged git commits.",
        false,
        "# Changelog Gen\n\n## Commit Grouping\n\nGroup breaking changes and upgrades cleanly.",
    );

    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | ---- | ---- | ---- | ------------- | --------- | ------ |\n\
         | skill | auth-audit | skills/auth-audit | Use when reviewing API handlers for security issues. | — | active |\n\
         | skill | query-audit | skills/query-audit | Use when reviewing API handlers for performance issues. | — | active |\n\
         | skill | changelog-gen | skills/changelog-gen | Use when generating release changelogs from merged git commits. | — | active |\n",
    )
    .unwrap();

    fs::create_dir_all(root.join("evals/routes")).unwrap();
    fs::write(
        root.join("evals/routes/core.md"),
        "# Routes\n\n\
         - Inspect JWT signing keys and OAuth scopes -> skills/auth-audit\n\
         - Trace N+1 database queries and flamegraphs -> skills/query-audit\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();

    // 1. Offline mode
    let offline_plan = evolve::propose(&ws, &ProposeOptions::default(), None).unwrap();
    assert_eq!(offline_plan.provider, "offline");
    assert_eq!(offline_plan.baseline_collisions, 1);
    assert_eq!(offline_plan.baseline_accuracy, Some(0.0));

    let rewrites: Vec<_> = offline_plan
        .proposals
        .iter()
        .filter(|p| p.kind == ProposalKind::RewriteDescription)
        .collect();
    assert!(
        !rewrites.is_empty(),
        "expected at least one RewriteDescription proposal: {:?}",
        offline_plan.proposals
    );
    for rw in &rewrites {
        assert!(rw.verified_improvement);
        assert!(rw.after_text.starts_with("Use when "));
        assert_ne!(rw.before_text.as_deref(), Some(rw.after_text.as_str()));
        assert!(rw.metrics.after_collisions <= rw.metrics.before_collisions);
        if let (Some(b), Some(a)) = (rw.metrics.before_accuracy, rw.metrics.after_accuracy) {
            assert!(a >= b);
        }
    }

    let eval_tasks: Vec<_> = offline_plan
        .proposals
        .iter()
        .filter(|p| p.kind == ProposalKind::CreateEvalTask)
        .collect();
    assert_eq!(eval_tasks.len(), 3);
    assert!(
        eval_tasks
            .iter()
            .all(|p| p.verified_improvement && p.target_file.starts_with("evals/tasks/"))
    );

    let route_cases: Vec<_> = offline_plan
        .proposals
        .iter()
        .filter(|p| p.kind == ProposalKind::AddRouteCases)
        .collect();
    assert_eq!(route_cases.len(), 1);
    assert_eq!(route_cases[0].asset_path, "skills/changelog-gen");
    assert_eq!(route_cases[0].target_file, "evals/routes/evolved.md");
    assert!(
        route_cases[0]
            .after_text
            .contains("-> skills/changelog-gen")
    );
    assert!(route_cases[0].verified_improvement);

    // 2. LLM-assisted mode via StubProvider
    let provider = StubProvider::new(|req| {
        assert!(req.json_mode);
        assert_eq!(req.model, "qwen2.5:7b");
        if req.prompt.contains("\"description\"") {
            if req.prompt.contains("skills/auth-audit") {
                Ok(serde_json::json!({
                    "description": "Use when inspecting JWT signing keys, OAuth scopes, and session cookies.",
                    "rationale": "Uses auth-audit domain terms and removes shared generic words."
                })
                .to_string())
            } else {
                Ok(serde_json::json!({
                    "description": "Use when tracing slow N+1 database queries, indexes, and flamegraphs.",
                    "rationale": "Uses query-audit domain terms and removes shared generic words."
                })
                .to_string())
            }
        } else {
            Ok(serde_json::json!({
                "prompt": "Apply this workflow to a representative workspace scenario.",
                "criteria": ["Produces concrete, verified output."]
            })
            .to_string())
        }
    });

    let llm_plan = evolve::propose(
        &ws,
        &ProposeOptions {
            model: Some("qwen2.5:7b".to_string()),
            timeout_secs: 30,
            collision_threshold: 0.5,
            max_proposals: 10,
        },
        Some(&provider),
    )
    .unwrap();

    assert_eq!(llm_plan.provider, "stub:qwen2.5:7b");
    assert!(!provider.requests().is_empty());
    let llm_rewrites: Vec<_> = llm_plan
        .proposals
        .iter()
        .filter(|p| p.kind == ProposalKind::RewriteDescription)
        .collect();
    assert_eq!(llm_rewrites.len(), 2);
    assert!(llm_rewrites.iter().all(|p| p.verified_improvement));
    assert_eq!(
        llm_rewrites.last().unwrap().metrics.after_accuracy,
        Some(1.0)
    );
    assert_eq!(llm_rewrites.last().unwrap().metrics.after_collisions, 0);

    // 3. Invalid JSON from provider must fail cleanly without fallback
    let bad_provider = StubProvider::new(|_| Ok("not valid json".to_string()));
    let err = evolve::propose(
        &ws,
        &ProposeOptions {
            model: Some("qwen2.5:7b".to_string()),
            ..Default::default()
        },
        Some(&bad_provider),
    )
    .expect_err("invalid JSON from provider must error");
    assert!(err.to_string().to_ascii_lowercase().contains("json"));
}

#[test]
fn apply_is_dry_run_by_default_and_rollback_restores_exact_workspace_state() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Use CRLF in auth-audit SKILL.md to verify rollback restores exact bytes!
    fs::create_dir_all(root.join("skills/auth-audit")).unwrap();
    let orig_auth_skill = "---\r\nname: auth-audit\r\ndescription: Use when reviewing API handlers for security issues.\r\nevals: none\r\n---\r\n\r\n# Auth Audit\r\n\r\nInspect JWT signing keys and OAuth scopes.\r\n";
    fs::write(root.join("skills/auth-audit/SKILL.md"), orig_auth_skill).unwrap();

    write_skill(
        root,
        "query-audit",
        "Use when reviewing API handlers for performance issues.",
        true,
        "# Query Audit\n\nInspect N+1 database queries and flamegraphs.",
    );
    write_skill(
        root,
        "changelog-gen",
        "Use when generating release changelogs from merged git commits.",
        false,
        "# Changelog Gen\n\nGroup merged commits into upgrade notes.",
    );

    let orig_index = "\
| Type  | Name          | Path                 | What it's for                                                  | Harnesses | Status |
| ----- | ------------- | -------------------- | -------------------------------------------------------------- | --------- | ------ |
| skill | auth-audit    | skills/auth-audit    | Use when reviewing API handlers for security issues.           | —         | active |
| skill | query-audit   | skills/query-audit   | Use when reviewing API handlers for performance issues.        | —         | active |
| skill | changelog-gen | skills/changelog-gen | Use when generating release changelogs from merged git commits. | —         | active |
";
    fs::write(root.join("INDEX.md"), orig_index).unwrap();

    fs::create_dir_all(root.join("evals/routes")).unwrap();
    fs::write(
        root.join("evals/routes/core.md"),
        "- Inspect JWT signing keys and OAuth scopes -> skills/auth-audit\n\
         - Trace N+1 database queries and flamegraphs -> skills/query-audit\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let orig_query_skill = fs::read_to_string(root.join("skills/query-audit/SKILL.md")).unwrap();

    let plan = evolve::propose(&ws, &ProposeOptions::default(), None).unwrap();
    assert!(!plan.proposals.is_empty());

    // 1. Dry-run apply must leave workspace byte-identical and create no `.perac-evolution/`.
    let dry_report = evolve::apply(&ws, &plan.proposals, false).unwrap();
    assert!(!dry_report.apply);
    assert!(dry_report.record_id.is_none());
    assert!(!dry_report.touched_files.is_empty());
    assert!(!root.join(".perac-evolution").exists());
    assert!(!root.join("evals/routes/evolved.md").exists());
    assert!(!root.join("evals/tasks").exists());
    assert_eq!(
        fs::read_to_string(root.join("skills/auth-audit/SKILL.md")).unwrap(),
        orig_auth_skill
    );
    assert_eq!(
        fs::read_to_string(root.join("INDEX.md")).unwrap(),
        orig_index
    );

    // 2. Real apply mutates workspace cleanly, keeps `checks::run` green, and records history.
    let apply_report = evolve::apply(&ws, &plan.proposals, true).unwrap();
    assert!(apply_report.apply);
    let record_id = apply_report
        .record_id
        .clone()
        .expect("applied run must return record_id");
    assert!(record_id.starts_with("evo-"));
    assert!(
        record_id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    );

    // Workspace passes all checks, has zero collisions, and achieves 100% lexical routing accuracy!
    let check_report = checks::run(&ws);
    assert!(
        check_report.ok,
        "evolved workspace failed checks: {:?}",
        check_report.problems
    );
    let carried = budget::carried(&budget::measure(&ws));
    assert!(
        budget::collisions(&carried, 0.5).is_empty(),
        "collisions remained after apply"
    );
    let suite = route::load_cases(&ws);
    assert!(
        suite.problems.is_empty(),
        "route problems: {:?}",
        suite.problems
    );
    let routed = route::run_lexical(&ws, &suite);
    assert_eq!(routed.accuracy, 1.0, "routed: {:?}", routed.results);
    let task_set = evals::load_tasks(&ws);
    assert!(
        task_set.problems.is_empty(),
        "task problems: {:?}",
        task_set.problems
    );
    assert_eq!(task_set.tasks.len(), 3);

    let hist = evolve::history(&ws).unwrap();
    assert_eq!(hist.len(), 1);
    assert_eq!(hist[0].id, record_id);
    assert!(!hist[0].rolled_back);

    // 3. Dry-run rollback is read-only.
    let dry_rb = evolve::rollback(&ws, &record_id, false).unwrap();
    assert!(!dry_rb.apply);
    assert_eq!(dry_rb.record_id, record_id);
    assert!(!dry_rb.restored_files.is_empty());
    assert!(!dry_rb.deleted_files.is_empty());
    assert!(root.join("evals/routes/evolved.md").exists());
    assert!(!evolve::history(&ws).unwrap()[0].rolled_back);

    // 4. Reject path traversal IDs cleanly.
    assert!(evolve::rollback(&ws, "../evil", true).is_err());
    assert!(evolve::rollback(&ws, "evo/nested", true).is_err());
    assert!(evolve::rollback(&ws, "", true).is_err());

    // 5. Real rollback restores exact pre-evolution bytes and deletes created files.
    let rb = evolve::rollback(&ws, &record_id, true).unwrap();
    assert!(rb.apply);
    assert_eq!(
        fs::read_to_string(root.join("skills/auth-audit/SKILL.md")).unwrap(),
        orig_auth_skill
    );
    assert_eq!(
        fs::read_to_string(root.join("skills/query-audit/SKILL.md")).unwrap(),
        orig_query_skill
    );
    assert_eq!(
        fs::read_to_string(root.join("INDEX.md")).unwrap(),
        orig_index
    );
    assert!(!root.join("evals/routes/evolved.md").exists());
    assert!(!root.join("evals/tasks/auth-audit.md").exists());
    assert!(!root.join("evals/tasks/query-audit.md").exists());
    assert!(!root.join("evals/tasks/changelog-gen.md").exists());

    let hist_after = evolve::history(&ws).unwrap();
    assert_eq!(hist_after.len(), 1);
    assert!(hist_after[0].rolled_back);

    // 6. Double-rollback is rejected.
    assert!(evolve::rollback(&ws, &record_id, true).is_err());
}

#[test]
fn evolve_handles_agents_same_name_evals_duplicate_routes_and_newest_first_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_skill(
        root,
        "audit",
        "Use when auditing Rust crates for unsafe patterns.",
        false,
        "# Audit Skill\n\n## Unsafe Blocks\n\nInspect unsafe blocks and FFI invariants.",
    );
    fs::create_dir_all(root.join("agents")).unwrap();
    fs::write(
        root.join("agents/audit.md"),
        "---\nname: audit\ndescription: Use when auditing API endpoints for auth regressions.\n---\n\n# Audit Agent\n\n## Auth Middleware\n\nInspect JWT middleware and role checks.\n",
    )
    .unwrap();
    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | ---- | ---- | ---- | ------------- | --------- | ------ |\n\
         | skill | audit | skills/audit | Use when auditing Rust crates for unsafe patterns. | — | active |\n\
         | agent | audit | agents/audit.md | Use when auditing API endpoints for auth regressions. | — | active |\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let plan = evolve::propose(&ws, &ProposeOptions::default(), None).unwrap();

    // Both `agents/audit.md` and `skills/audit` must receive distinct eval task paths.
    let eval_props: Vec<_> = plan
        .proposals
        .iter()
        .filter(|p| p.kind == ProposalKind::CreateEvalTask)
        .collect();
    assert_eq!(eval_props.len(), 2);
    assert_ne!(eval_props[0].target_file, eval_props[1].target_file);

    let route_props: Vec<_> = plan
        .proposals
        .iter()
        .filter(|p| p.kind == ProposalKind::AddRouteCases)
        .collect();
    assert_eq!(route_props.len(), 2);

    // Apply eval proposals first, then route proposals, and verify newest-first history ordering.
    let r1 = evolve::apply(&ws, &[eval_props[0].clone(), eval_props[1].clone()], true).unwrap();
    let r2 = evolve::apply(&ws, &[route_props[0].clone(), route_props[1].clone()], true).unwrap();

    let hist = evolve::history(&ws).unwrap();
    assert_eq!(hist.len(), 2);
    assert_eq!(hist[0].id, r2.record_id.unwrap());
    assert_eq!(hist[1].id, r1.record_id.unwrap());

    // Applying the same route proposal again must not duplicate lines in evals/routes/evolved.md.
    let dup = evolve::apply(&ws, &[route_props[0].clone()], true).unwrap();
    assert!(dup.record_id.is_none());
    assert!(dup.touched_files.is_empty());

    assert!(checks::run(&ws).ok);
    let suite = route::load_cases(&ws);
    assert!(suite.problems.is_empty());
    assert_eq!(suite.cases.len(), 2);
    assert_eq!(route::run_lexical(&ws, &suite).accuracy, 1.0);
}
