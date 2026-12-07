use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{Duration, Utc};
use perac_core::evolve::{
    self, EvolutionProposal, GapMineOptions, ProposalKind, ProposalMetrics, ProposeOptions,
};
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
    // `auth-audit` and `query-audit` declare `evals: none`, so only unwaived `changelog-gen` gets a task.
    assert_eq!(eval_tasks.len(), 1);
    assert_eq!(eval_tasks[0].asset_path, "skills/changelog-gen");
    assert!(
        eval_tasks[0].verified_improvement && eval_tasks[0].target_file.starts_with("evals/tasks/")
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
    assert_eq!(task_set.tasks.len(), 1);
    assert_eq!(task_set.tasks[0].asset, "skills/changelog-gen");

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

fn dummy_proposal(
    id: &str,
    kind: ProposalKind,
    asset_path: &str,
    target_file: &str,
    after_text: &str,
) -> EvolutionProposal {
    EvolutionProposal {
        id: id.to_string(),
        kind,
        asset_path: asset_path.to_string(),
        target_file: target_file.to_string(),
        title: format!("Test {id}"),
        rationale: "Test proposal".to_string(),
        before_text: None,
        after_text: after_text.to_string(),
        metrics: ProposalMetrics {
            before_accuracy: None,
            after_accuracy: None,
            before_collisions: 0,
            after_collisions: 0,
        },
        verified_improvement: true,
    }
}

#[test]
fn apply_rejects_out_of_scope_targets_and_invalid_route_lines() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_skill(
        root,
        "alpha",
        "Use when refactoring alpha modules cleanly.",
        true,
        "# Alpha\n\nRefactor alpha.",
    );
    fs::write(root.join("README.md"), "# Workspace README\n").unwrap();
    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | alpha | skills/alpha | Use when refactoring alpha modules cleanly. | — | active |\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();

    // 1. CreateEvalTask targeting hooks/pre-commit, _template.md, or nested subdirs must fail without touching disk.
    for bad_target in [
        "hooks/pre-commit",
        "evals/tasks/_template.md",
        "evals/tasks/nested/alpha.md",
    ] {
        let prop = dummy_proposal(
            "bad-eval",
            ProposalKind::CreateEvalTask,
            "skills/alpha",
            bad_target,
            "---\nasset: skills/alpha\n---\n\n## Prompt\n\nHi\n\n## Pass criteria\n\n- Ok\n",
        );
        assert!(
            evolve::apply(&ws, &[prop], true).is_err(),
            "expected CreateEvalTask rejection for {bad_target}"
        );
    }
    assert!(!root.join("hooks/pre-commit").exists());
    assert!(!root.join(".perac-evolution").exists());

    // 2. AddRouteCases targeting INDEX.md, _template.md, or non-route lines must fail.
    for (target, body) in [
        ("INDEX.md", "- Refactor alpha -> skills/alpha"),
        (
            "evals/routes/_template.md",
            "- Refactor alpha -> skills/alpha",
        ),
        ("evals/routes/evolved.md", "arbitrary prose without bullet"),
        ("evals/routes/evolved.md", "- missing arrow target"),
        ("evals/routes/evolved.md", "- -> skills/alpha"),
        ("evals/routes/evolved.md", "- bad target -> plugins/alpha"),
        ("evals/routes/evolved.md", "   \n  "),
    ] {
        let prop = dummy_proposal(
            "bad-route",
            ProposalKind::AddRouteCases,
            "skills/alpha",
            target,
            body,
        );
        assert!(
            evolve::apply(&ws, &[prop], true).is_err(),
            "expected AddRouteCases rejection for target={target} body={body:?}"
        );
    }
    assert!(!root.join("evals/routes/evolved.md").exists());

    // 3. RewriteDescription targeting README.md, INDEX.md, or mismatched asset_path must fail.
    for (asset_path, target) in [
        ("skills/alpha", "README.md"),
        ("skills/alpha", "INDEX.md"),
        ("skills/other", "skills/alpha/SKILL.md"),
        ("agents/alpha.md", "skills/alpha/SKILL.md"),
    ] {
        let prop = dummy_proposal(
            "bad-rewrite",
            ProposalKind::RewriteDescription,
            asset_path,
            target,
            "Use when safely refactoring alpha modules.",
        );
        assert!(
            evolve::apply(&ws, &[prop], true).is_err(),
            "expected RewriteDescription rejection for asset_path={asset_path} target={target}"
        );
    }
    assert_eq!(
        fs::read_to_string(root.join("README.md")).unwrap(),
        "# Workspace README\n"
    );

    // 4. Valid Unicode arrow route line under evals/routes/<kebab>.md is accepted.
    let valid_unicode = dummy_proposal(
        "ok-route",
        ProposalKind::AddRouteCases,
        "skills/alpha",
        "evals/routes/evolved.md",
        "- Refactor alpha module → skills/alpha",
    );
    let applied = evolve::apply(&ws, &[valid_unicode], true).unwrap();
    assert!(applied.apply);
    assert!(root.join("evals/routes/evolved.md").is_file());
}

#[test]
fn rollback_rejects_out_of_order_overlap_and_succeeds_in_reverse_order() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_skill(
        root,
        "alpha",
        "Use when handling alpha tasks.",
        true,
        "# Alpha\n\nAlpha body.",
    );
    write_skill(
        root,
        "beta",
        "Use when handling beta tasks.",
        true,
        "# Beta\n\nBeta body.",
    );

    let orig_index = "\
| Type  | Name  | Path         | What it's for                  | Harnesses | Status |
| ----- | ----- | ------------ | ------------------------------ | --------- | ------ |
| skill | alpha | skills/alpha | Use when handling alpha tasks. | —         | active |
| skill | beta  | skills/beta  | Use when handling beta tasks.  | —         | active |
";
    fs::write(root.join("INDEX.md"), orig_index).unwrap();
    let orig_alpha = fs::read_to_string(root.join("skills/alpha/SKILL.md")).unwrap();
    let orig_beta = fs::read_to_string(root.join("skills/beta/SKILL.md")).unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();

    // Evolution A touches skills/alpha/SKILL.md and INDEX.md.
    let prop_a = dummy_proposal(
        "rewrite-skill-alpha",
        ProposalKind::RewriteDescription,
        "skills/alpha",
        "skills/alpha/SKILL.md",
        "Use when handling specialized alpha AST rewrites.",
    );
    let rep_a = evolve::apply(&ws, &[prop_a], true).unwrap();
    let id_a = rep_a.record_id.expect("id_a");
    let index_after_a = fs::read_to_string(root.join("INDEX.md")).unwrap();

    // Evolution B touches skills/beta/SKILL.md and INDEX.md (overlapping on INDEX.md).
    let prop_b = dummy_proposal(
        "rewrite-skill-beta",
        ProposalKind::RewriteDescription,
        "skills/beta",
        "skills/beta/SKILL.md",
        "Use when handling specialized beta schema checks.",
    );
    let rep_b = evolve::apply(&ws, &[prop_b], true).unwrap();
    let id_b = rep_b.record_id.expect("id_b");
    let index_after_b = fs::read_to_string(root.join("INDEX.md")).unwrap();

    // Rolling back A while B is still active must fail (both dry-run and apply) and name B!
    let dry_err =
        evolve::rollback(&ws, &id_a, false).expect_err("dry-run out-of-order rollback must fail");
    assert!(
        dry_err.to_string().contains(&id_b),
        "expected error naming {id_b}, got: {dry_err}"
    );
    let apply_err =
        evolve::rollback(&ws, &id_a, true).expect_err("apply out-of-order rollback must fail");
    assert!(
        apply_err.to_string().contains(&id_b),
        "expected error naming {id_b}, got: {apply_err}"
    );
    assert_eq!(
        fs::read_to_string(root.join("INDEX.md")).unwrap(),
        index_after_b
    );

    // Rolling back B first succeeds and restores INDEX.md to post-A state.
    let rb_b = evolve::rollback(&ws, &id_b, true).unwrap();
    assert!(rb_b.apply);
    assert_eq!(
        fs::read_to_string(root.join("skills/beta/SKILL.md")).unwrap(),
        orig_beta
    );
    assert_eq!(
        fs::read_to_string(root.join("INDEX.md")).unwrap(),
        index_after_a
    );

    // Now rolling back A succeeds cleanly and restores exact original workspace state.
    let rb_a = evolve::rollback(&ws, &id_a, true).unwrap();
    assert!(rb_a.apply);
    assert_eq!(
        fs::read_to_string(root.join("skills/alpha/SKILL.md")).unwrap(),
        orig_alpha
    );
    assert_eq!(
        fs::read_to_string(root.join("INDEX.md")).unwrap(),
        orig_index
    );
}

#[test]
fn offline_rewrite_prioritizes_asset_body_over_missed_prompt_phrasing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    write_skill(
        root,
        "pg-vacuum",
        "Use when inspecting database tables for maintenance issues.",
        true,
        "# PG Vacuum\n\n## Autovacuum Freeze & Dead Tuples\n\nTune postgres autovacuum thresholds, dead tuples, and bloat recovery.",
    );
    write_skill(
        root,
        "pg-backup",
        "Use when inspecting database tables for backup issues.",
        true,
        "# PG Backup\n\n## WAL Archiving & PITR\n\nConfigure pg_basebackup snapshots and point-in-time recovery.",
    );
    fs::write(
        root.join("INDEX.md"),
        "| Type | Name | Path | What it's for | Harnesses | Status |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | skill | pg-vacuum | skills/pg-vacuum | Use when inspecting database tables for maintenance issues. | — | active |\n\
         | skill | pg-backup | skills/pg-backup | Use when inspecting database tables for backup issues. | — | active |\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("evals/routes")).unwrap();
    fs::write(
        root.join("evals/routes/core.md"),
        "- Reclaim storage bloat from dead tuples during autovacuum -> skills/pg-vacuum\n\
         - Configure WAL archiving snapshots for recovery -> skills/pg-backup\n",
    )
    .unwrap();

    let ws = Workspace::open(root.to_path_buf()).unwrap();
    let plan = evolve::propose(&ws, &ProposeOptions::default(), None).unwrap();
    let vacuum_rewrite = plan
        .proposals
        .iter()
        .find(|p| p.kind == ProposalKind::RewriteDescription && p.asset_path == "skills/pg-vacuum")
        .expect("expected RewriteDescription for skills/pg-vacuum");

    let lower = vacuum_rewrite.after_text.to_ascii_lowercase();
    // Heading/body terms ("autovacuum", "freeze", "dead", "tuples", "postgres") must appear ahead of prompt-only words like "reclaim".
    assert!(
        lower.contains("autovacuum") && lower.contains("freeze"),
        "expected domain heading terms in rewrite: {}",
        vacuum_rewrite.after_text
    );
    assert!(
        !lower.contains("reclaim"),
        "rewrite should prioritize asset headings/body over missed prompt phrasing: {}",
        vacuum_rewrite.after_text
    );
}
