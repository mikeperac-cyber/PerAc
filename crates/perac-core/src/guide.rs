use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::audit::{self, AuditReport, AuditSeverity};
use crate::doctor::{self, DoctorOptions, HarnessHealth};
use crate::evals::{self, EvalResultSummary, EvalTask};
use crate::harness::HarnessKind;
use crate::plugins::{self, normalize_and_validate_entry};
use crate::prune::{self, PruneCard, PruneVerdict};
use crate::route;
use crate::usage::{self, UsageOptions, UsageSource};
use crate::{
    AssetType, BudgetItem, Catalog, CheckReport, Collision, DoctorReport, IndexTable, PeracError,
    Status, Workspace, text,
};

const DEFAULT_BUDGET_LIMIT: usize = 1500;
const COLLISION_THRESHOLD: f64 = 0.5;
const MAX_GUIDED_ACTIONS: usize = 20;
const AMBIGUITY_DELTA: f64 = 0.12;

/// Priority tier for a [`GuidedAction`] emitted by [`diagnose`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionPriority {
    Critical,
    High,
    Medium,
    Low,
}

/// Machine-actionable category tag for a [`GuidedAction`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GuidedActionKind {
    FixCheck,
    FixSecurity,
    RepairHarnesses,
    SyncHarnesses,
    ResolveCollision,
    TuneDescription,
    GenerateEvalTask,
    RunEval,
    RunRoute,
    DeprecateUnused,
    InspectPlugin,
}

/// Score breakdown for a single workspace health pillar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PillarScore {
    pub pillar: String,
    pub score: u8,
    pub max_score: u8,
    pub summary: String,
}

/// Prioritized, CLI-backed remediation step emitted by [`diagnose`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuidedAction {
    pub id: String,
    pub priority: ActionPriority,
    pub pillar: String,
    pub kind: GuidedActionKind,
    pub title: String,
    pub reason: String,
    pub target_asset: Option<String>,
    pub cli_command: String,
    pub auto_fixable: bool,
}

/// Complete workspace diagnostic health score and prioritized action list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuideReport {
    pub health_score: u8,
    pub grade: String,
    pub trust_score: u8,
    pub audit_findings: usize,
    pub pillars: Vec<PillarScore>,
    pub actions: Vec<GuidedAction>,
    pub routing_accuracy: Option<f64>,
    pub active_assets: usize,
    pub total_tokens: usize,
}

/// Configuration for [`diagnose`].
#[derive(Debug, Clone, Default)]
pub struct GuideOptions {
    pub base_overrides: BTreeMap<HarnessKind, PathBuf>,
    pub usage_roots: BTreeMap<HarnessKind, PathBuf>,
    pub budget_limit: Option<usize>,
    pub stale_days: u64,
    pub include_usage: bool,
}

/// Ranked asset recommendation returned by [`recommend_for_task`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetRecommendation {
    pub path: String,
    pub asset_type: AssetType,
    pub name: String,
    pub description: String,
    pub confidence: f64,
    pub matched_terms: Vec<String>,
}

/// Single ordered step in a synthesized multi-phase workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowStep {
    pub step: usize,
    pub phase: String,
    pub asset_path: String,
    pub reason: String,
}

/// Task-level guidance containing asset rankings, plugin matches, ambiguity warning, and workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskGuidance {
    pub task: String,
    pub recommendations: Vec<AssetRecommendation>,
    pub recommended_plugins: Vec<String>,
    pub ambiguity_warning: Option<String>,
    pub workflow: Vec<WorkflowStep>,
}

/// Synthesizes checks, harness health, context budget, routing, evals, plugins, and optional
/// transcript usage into a 0–100 Workspace Health Score and prioritized action plan.
pub fn diagnose(ws: &Workspace, opts: &GuideOptions) -> Result<GuideReport, PeracError> {
    let check_report = crate::checks::run(ws);
    let doctor_report = doctor::audit(
        ws,
        &DoctorOptions {
            targets: Vec::new(),
            base_overrides: opts.base_overrides.clone(),
            expected_mcps: vec!["perac".to_string()],
            fix: false,
            apply: false,
        },
    )?;

    let audit_report = audit::scan_workspace(ws)?;
    let all_items = crate::budget::measure(ws);
    let active_items = crate::budget::carried(&all_items);
    let collisions = crate::budget::collisions(&active_items, COLLISION_THRESHOLD);

    Ok(diagnose_with_snapshot(
        ws,
        opts,
        &check_report,
        &doctor_report,
        &audit_report,
        &active_items,
        &collisions,
    ))
}

/// Synthesizes a 0–100 Workspace Health Score and prioritized action plan from precomputed
/// check, doctor, audit, budget, and collision snapshots without re-scanning the workspace.
pub fn diagnose_with_snapshot(
    ws: &Workspace,
    opts: &GuideOptions,
    check_report: &CheckReport,
    doctor_report: &DoctorReport,
    audit_report: &AuditReport,
    active_items: &[BudgetItem],
    collisions: &[Collision],
) -> GuideReport {
    let active_assets = active_items.len();
    let total_tokens = crate::budget::total(active_items);

    let route_suite = route::load_cases(ws);
    let route_report = if route_suite.cases.is_empty() {
        None
    } else {
        let candidates = route::candidates_from_budget_items(active_items);
        Some(route::run_lexical_with_candidates(
            &route_suite,
            &candidates,
        ))
    };
    let routing_accuracy = route_report.as_ref().map(|r| r.accuracy);

    let task_set = evals::load_tasks(ws);
    let eval_results = evals::list_results(ws);
    let plugin_bundles = plugins::list(ws);

    let mut actions = Vec::new();

    let hygiene_pillar = score_hygiene(check_report, &plugin_bundles, &mut actions);
    let wiring_pillar = score_wiring(&doctor_report.per_harness, &mut actions);
    let budget_routing_pillar = score_budget_and_routing(
        total_tokens,
        opts.budget_limit.unwrap_or(DEFAULT_BUDGET_LIMIT),
        collisions,
        &route_suite,
        route_report.as_ref(),
        active_assets,
        &mut actions,
    );
    let security_pillar = score_security(audit_report, &mut actions);
    let eval_pillar = score_eval_proof(
        ws,
        active_items,
        &task_set.tasks,
        &task_set.problems,
        &eval_results,
        &mut actions,
    );
    let utilization_pillar = score_utilization(ws, opts, &mut actions);

    let pillars = vec![
        hygiene_pillar,
        wiring_pillar,
        budget_routing_pillar,
        security_pillar,
        eval_pillar,
        utilization_pillar,
    ];

    let trust_score = audit_report.trust_score;
    let audit_findings = audit_report.findings.iter().filter(|f| !f.waived).count();

    let health_score: u8 = pillars.iter().map(|p| p.score).sum();
    let grade = match health_score {
        90..=100 => "A",
        80..=89 => "B",
        70..=79 => "C",
        55..=69 => "D",
        _ => "F",
    }
    .to_string();

    actions.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.id.cmp(&b.id)));
    let mut seen_ids = HashSet::new();
    actions.retain(|a| seen_ids.insert(a.id.clone()));
    actions.truncate(MAX_GUIDED_ACTIONS);

    GuideReport {
        health_score,
        grade,
        trust_score,
        audit_findings,
        pillars,
        actions,
        routing_accuracy,
        active_assets,
        total_tokens,
    }
}

/// Recommends active skills/agents, matching plugin bundles, ambiguity warnings, and a
/// multi-phase workflow for a natural-language task description.
pub fn recommend_for_task(ws: &Workspace, task: &str, limit: usize) -> TaskGuidance {
    let candidates = load_active_candidates(ws);
    let query_tokens = text::token_set(task);

    struct ScoredCandidate {
        raw_score: f64,
        asset_type: AssetType,
        name: String,
        path: String,
        description: String,
        matched_terms: Vec<String>,
    }

    let mut scored = Vec::new();
    if !query_tokens.is_empty() {
        for cand in &candidates {
            let name_cov = text::coverage(&query_tokens, &cand.name_tokens);
            let desc_cov = text::coverage(&query_tokens, &cand.desc_tokens);
            let desc_jac = text::jaccard(&query_tokens, &cand.desc_tokens);
            let raw_score = name_cov * 2.0 + desc_cov + desc_jac * 0.5;
            if raw_score <= 0.0 {
                continue;
            }

            let matched_terms: Vec<String> = query_tokens
                .iter()
                .filter(|tok| cand.name_tokens.contains(*tok) || cand.desc_tokens.contains(*tok))
                .cloned()
                .collect();

            scored.push(ScoredCandidate {
                raw_score,
                asset_type: cand.asset_type,
                name: cand.name.clone(),
                path: cand.path.clone(),
                description: cand.description.clone(),
                matched_terms,
            });
        }
    }

    scored.sort_by(|a, b| {
        b.raw_score
            .total_cmp(&a.raw_score)
            .then_with(|| a.path.cmp(&b.path))
    });

    let max_raw = scored.first().map(|c| c.raw_score).unwrap_or(0.0);
    let mut full_recs: Vec<AssetRecommendation> = scored
        .iter()
        .map(|c| {
            let norm = if max_raw > 0.0 {
                ((c.raw_score / max_raw) * 10_000.0).round() / 10_000.0
            } else {
                0.0
            };
            AssetRecommendation {
                path: c.path.clone(),
                asset_type: c.asset_type,
                name: c.name.clone(),
                description: c.description.clone(),
                confidence: norm.clamp(0.0, 1.0),
                matched_terms: c.matched_terms.clone(),
            }
        })
        .collect();

    let ambiguity_warning = if full_recs.len() >= 2
        && full_recs[0].confidence > 0.0
        && full_recs[1].confidence > 0.0
        && (full_recs[0].confidence - full_recs[1].confidence) <= AMBIGUITY_DELTA
    {
        Some(format!(
            "Ambiguous match between {} ({:.2}) and {} ({:.2}) — run `perac evolve propose` to disambiguate triggers",
            full_recs[0].path, full_recs[0].confidence, full_recs[1].path, full_recs[1].confidence
        ))
    } else {
        None
    };

    let workflow = synthesize_workflow(task, &candidates);

    full_recs.truncate(limit);
    let recommended_plugins = match_plugins_for_recommendations(ws, &full_recs);

    TaskGuidance {
        task: task.to_string(),
        recommendations: full_recs,
        recommended_plugins,
        ambiguity_warning,
        workflow,
    }
}

fn score_hygiene(
    check_report: &crate::CheckReport,
    plugin_bundles: &[plugins::PluginBundle],
    actions: &mut Vec<GuidedAction>,
) -> PillarScore {
    let problems = check_report.problems.len();
    let warnings = check_report.warnings.len();
    let deduction = (problems * 4).min(20) + warnings.min(4);
    let score = 20usize.saturating_sub(deduction) as u8;

    if !check_report.ok {
        let first_problem = check_report
            .problems
            .first()
            .cloned()
            .unwrap_or_else(|| "workspace validation failed".to_string());
        actions.push(GuidedAction {
            id: "fix-check:workspace".to_string(),
            priority: ActionPriority::Critical,
            pillar: "Hygiene".to_string(),
            kind: GuidedActionKind::FixCheck,
            title: "Fix workspace validation problems".to_string(),
            reason: format!("{problems} check problem(s) — first: {first_problem}"),
            target_asset: extract_asset_from_message(&first_problem),
            cli_command: "perac check".to_string(),
            auto_fixable: false,
        });
    }

    for bundle in plugin_bundles {
        if !bundle.valid {
            let detail = if bundle.missing_entries.is_empty() {
                "plugin manifest failed validation".to_string()
            } else {
                format!(
                    "missing or invalid entries: {}",
                    bundle.missing_entries.join(", ")
                )
            };
            actions.push(GuidedAction {
                id: format!("inspect-plugin:{}", bundle.name),
                priority: ActionPriority::High,
                pillar: "Hygiene".to_string(),
                kind: GuidedActionKind::InspectPlugin,
                title: format!("Inspect invalid plugin {}", bundle.name),
                reason: detail,
                target_asset: Some(bundle.path.clone()),
                cli_command: "perac check".to_string(),
                auto_fixable: false,
            });
        }
    }

    let summary = if problems == 0 && warnings == 0 {
        "all workspace checks pass".to_string()
    } else {
        format!("{problems} problem(s), {warnings} warning(s)")
    };

    PillarScore {
        pillar: "Hygiene".to_string(),
        score,
        max_score: 20,
        summary,
    }
}

fn score_wiring(per_harness: &[HarnessHealth], actions: &mut Vec<GuidedAction>) -> PillarScore {
    let present: Vec<&HarnessHealth> = per_harness.iter().filter(|h| h.present).collect();
    if present.is_empty() {
        actions.push(GuidedAction {
            id: "sync-harnesses:initial".to_string(),
            priority: ActionPriority::Low,
            pillar: "Wiring".to_string(),
            kind: GuidedActionKind::SyncHarnesses,
            title: "Sync workspace assets to harnesses".to_string(),
            reason: "no harness directories present yet; preview wiring with dry-run sync"
                .to_string(),
            target_asset: None,
            cli_command: "perac sync".to_string(),
            auto_fixable: true,
        });
        return PillarScore {
            pillar: "Wiring".to_string(),
            score: 20,
            max_score: 20,
            summary: "no harnesses present yet".to_string(),
        };
    }

    let mut dangling = 0usize;
    let mut drifted = 0usize;
    let mut missing = 0usize;
    let mut orphan = 0usize;
    let mut foreign = 0usize;
    let mut undrifted_copies = 0usize;

    for h in &present {
        dangling += h.dangling;
        drifted += h.drifted;
        missing += h.missing;
        orphan += h.orphan;
        foreign += h.foreign;
        undrifted_copies += h.copy.saturating_sub(h.drifted);
    }

    let deduction =
        (dangling * 4 + drifted * 4 + missing * 2 + foreign * 2 + orphan + undrifted_copies)
            .min(20);
    let score = 20usize.saturating_sub(deduction) as u8;

    if dangling > 0 || drifted > 0 {
        let auto_fixable = dangling > 0;
        actions.push(GuidedAction {
            id: "repair-harnesses:broken".to_string(),
            priority: ActionPriority::Critical,
            pillar: "Wiring".to_string(),
            kind: GuidedActionKind::RepairHarnesses,
            title: "Repair dangling or drifted harness links".to_string(),
            reason: format!("{dangling} dangling and {drifted} drifted asset(s) across harnesses"),
            target_asset: None,
            cli_command: if auto_fixable {
                "perac doctor --fix --apply".to_string()
            } else {
                "perac doctor".to_string()
            },
            auto_fixable,
        });
    }

    if missing > 0 {
        actions.push(GuidedAction {
            id: "sync-harnesses:missing".to_string(),
            priority: ActionPriority::High,
            pillar: "Wiring".to_string(),
            kind: GuidedActionKind::SyncHarnesses,
            title: "Sync missing assets to present harnesses".to_string(),
            reason: format!("{missing} expected asset link(s) missing across present harnesses"),
            target_asset: None,
            cli_command: "perac sync --apply".to_string(),
            auto_fixable: true,
        });
    }

    if undrifted_copies > 0 || orphan > 0 || foreign > 0 {
        let auto_fixable = undrifted_copies > 0;
        actions.push(GuidedAction {
            id: "repair-harnesses:hygiene".to_string(),
            priority: ActionPriority::Medium,
            pillar: "Wiring".to_string(),
            kind: GuidedActionKind::RepairHarnesses,
            title: "Clean up harness copies, orphans, or foreign links".to_string(),
            reason: format!(
                "{undrifted_copies} copy/copies, {orphan} orphan(s), {foreign} foreign link(s)"
            ),
            target_asset: None,
            cli_command: if auto_fixable {
                "perac doctor --fix --apply".to_string()
            } else {
                "perac doctor".to_string()
            },
            auto_fixable,
        });
    }

    let summary = if deduction == 0 {
        format!("{} harness(es) cleanly synced", present.len())
    } else {
        format!(
            "{dangling} dangling, {drifted} drifted, {missing} missing, {orphan} orphan across {} harness(es)",
            present.len()
        )
    };

    PillarScore {
        pillar: "Wiring".to_string(),
        score,
        max_score: 20,
        summary,
    }
}

fn score_security(audit_report: &AuditReport, actions: &mut Vec<GuidedAction>) -> PillarScore {
    let score = (((audit_report.trust_score as f64 / 100.0) * 15.0).round() as u8).min(15);
    let active_findings: Vec<_> = audit_report.findings.iter().filter(|f| !f.waived).collect();

    let mut crit_count = 0usize;
    let mut high_count = 0usize;
    let mut emitted = 0usize;
    for finding in &active_findings {
        match finding.severity {
            AuditSeverity::Critical => crit_count += 1,
            AuditSeverity::High => high_count += 1,
            AuditSeverity::Medium | AuditSeverity::Low => continue,
        }
        if emitted < 5 {
            let priority = match finding.severity {
                AuditSeverity::Critical => ActionPriority::Critical,
                AuditSeverity::High => ActionPriority::High,
                _ => continue,
            };
            actions.push(GuidedAction {
                id: format!(
                    "fix-security:{}:{}:{}",
                    finding.rule_id,
                    finding.path,
                    finding.line.unwrap_or(0)
                ),
                priority,
                pillar: "Security".to_string(),
                kind: GuidedActionKind::FixSecurity,
                title: format!("Fix {} in {}", finding.rule_id, finding.path),
                reason: finding.message.clone(),
                target_asset: extract_asset_root(&finding.path),
                cli_command: "perac audit".to_string(),
                auto_fixable: false,
            });
            emitted += 1;
        }
    }

    let summary = if active_findings.is_empty() {
        if audit_report.waived_count > 0 {
            format!(
                "trust score {}/100 ({}) — {} waived finding(s)",
                audit_report.trust_score, audit_report.grade, audit_report.waived_count
            )
        } else {
            format!(
                "trust score {}/100 ({}) — no findings",
                audit_report.trust_score, audit_report.grade
            )
        }
    } else {
        format!(
            "trust score {}/100 ({}) — {} finding(s) ({} critical, {} high)",
            audit_report.trust_score,
            audit_report.grade,
            active_findings.len(),
            crit_count,
            high_count
        )
    };

    PillarScore {
        pillar: "Security".to_string(),
        score,
        max_score: 15,
        summary,
    }
}

fn extract_asset_root(rel_path: &str) -> Option<String> {
    let parts: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
    match parts.as_slice() {
        ["skills", name, ..] => Some(format!("skills/{name}")),
        ["agents", file, ..] => Some(format!("agents/{file}")),
        ["plugins", name, ..] => Some(format!("plugins/{name}")),
        ["mcp", name, ..] => Some(format!("mcp/{name}")),
        _ => Some(rel_path.to_string()),
    }
}

fn score_budget_and_routing(
    total_tokens: usize,
    budget_limit: usize,
    collisions: &[crate::Collision],
    route_suite: &route::RouteSuite,
    route_report: Option<&route::RouteReport>,
    active_assets: usize,
    actions: &mut Vec<GuidedAction>,
) -> PillarScore {
    let mut deduction = 0usize;

    if budget_limit > 0 && total_tokens > budget_limit {
        let over_ratio = (total_tokens - budget_limit) as f64 / budget_limit as f64;
        let penalty = (over_ratio * 10.0).ceil().clamp(2.0, 8.0) as usize;
        deduction += penalty;
        let priority = if over_ratio >= 0.25 {
            ActionPriority::High
        } else {
            ActionPriority::Medium
        };
        actions.push(GuidedAction {
            id: "tune-description:budget".to_string(),
            priority,
            pillar: "Budget & Routing".to_string(),
            kind: GuidedActionKind::TuneDescription,
            title: "Reduce standing context token budget".to_string(),
            reason: format!(
                "carried descriptions use {total_tokens} tokens (limit {budget_limit})"
            ),
            target_asset: None,
            cli_command: "perac budget".to_string(),
            auto_fixable: false,
        });
    }

    if !collisions.is_empty() {
        deduction += (collisions.len() * 4).min(8);
        for c in collisions.iter().take(5) {
            actions.push(GuidedAction {
                id: format!("resolve-collision:{}:{}", c.a, c.b),
                priority: ActionPriority::High,
                pillar: "Budget & Routing".to_string(),
                kind: GuidedActionKind::ResolveCollision,
                title: format!("Disambiguate {} and {}", c.a, c.b),
                reason: format!("description Jaccard similarity is {:.2}", c.similarity),
                target_asset: Some(c.a.clone()),
                cli_command: "perac evolve propose".to_string(),
                auto_fixable: false,
            });
        }
    }

    if !route_suite.problems.is_empty() {
        deduction += (route_suite.problems.len() * 2).min(6);
        actions.push(GuidedAction {
            id: "run-route:check".to_string(),
            priority: ActionPriority::High,
            pillar: "Budget & Routing".to_string(),
            kind: GuidedActionKind::RunRoute,
            title: "Fix broken routing suite cases".to_string(),
            reason: format!(
                "{} problem(s) in evals/routes/: {}",
                route_suite.problems.len(),
                route_suite.problems[0]
            ),
            target_asset: None,
            cli_command: "perac route --check".to_string(),
            auto_fixable: false,
        });
    }

    if let Some(report) = route_report {
        if report.accuracy < 1.0 {
            let acc_penalty = ((1.0 - report.accuracy) * 10.0).ceil().min(10.0) as usize;
            deduction += acc_penalty;
            let priority = if report.accuracy < 0.85 {
                ActionPriority::High
            } else {
                ActionPriority::Medium
            };
            let first_miss = report.results.iter().find(|r| !r.ok);
            let reason = if let Some(top_conf) = report.confusions.first() {
                format!(
                    "lexical accuracy {:.0}% ({}/{}); top confusion: {}",
                    report.accuracy * 100.0,
                    report.right,
                    report.total,
                    top_conf.pair
                )
            } else if let Some(miss) = first_miss {
                format!(
                    "lexical accuracy {:.0}% ({}/{}); missed {}",
                    report.accuracy * 100.0,
                    report.right,
                    report.total,
                    miss.expected
                )
            } else {
                format!(
                    "lexical accuracy {:.0}% ({}/{})",
                    report.accuracy * 100.0,
                    report.right,
                    report.total
                )
            };
            actions.push(GuidedAction {
                id: "tune-description:routing".to_string(),
                priority,
                pillar: "Budget & Routing".to_string(),
                kind: GuidedActionKind::TuneDescription,
                title: "Sharpen triggers for misrouted assets".to_string(),
                reason,
                target_asset: first_miss.map(|m| m.expected.clone()),
                cli_command: "perac evolve propose".to_string(),
                auto_fixable: false,
            });
        }
    } else if active_assets > 0 {
        actions.push(GuidedAction {
            id: "run-route:add-suite".to_string(),
            priority: ActionPriority::Low,
            pillar: "Budget & Routing".to_string(),
            kind: GuidedActionKind::RunRoute,
            title: "Add prompt routing test cases".to_string(),
            reason: "no routing cases under evals/routes/ to guard trigger precision".to_string(),
            target_asset: None,
            cli_command: "perac route --check".to_string(),
            auto_fixable: false,
        });
    }

    let score = 20usize.saturating_sub(deduction.min(20)) as u8;
    let route_summary = match route_report {
        Some(r) => format!("lexical routing {:.0}%", r.accuracy * 100.0),
        None => "no routing cases".to_string(),
    };
    let summary = format!(
        "{total_tokens} tokens, {} collision(s), {route_summary}",
        collisions.len()
    );

    PillarScore {
        pillar: "Budget & Routing".to_string(),
        score,
        max_score: 20,
        summary,
    }
}

fn score_eval_proof(
    ws: &Workspace,
    active_items: &[BudgetItem],
    tasks: &[EvalTask],
    task_problems: &[String],
    results: &[EvalResultSummary],
    actions: &mut Vec<GuidedAction>,
) -> PillarScore {
    if !task_problems.is_empty() {
        actions.push(GuidedAction {
            id: "generate-eval-task:fix".to_string(),
            priority: ActionPriority::High,
            pillar: "Eval Proof".to_string(),
            kind: GuidedActionKind::GenerateEvalTask,
            title: "Fix invalid eval task definitions".to_string(),
            reason: format!(
                "{} eval task problem(s) — first: {}",
                task_problems.len(),
                task_problems[0]
            ),
            target_asset: None,
            cli_command: "perac eval check".to_string(),
            auto_fixable: false,
        });
    }

    if active_items.is_empty() {
        let score = 15usize.saturating_sub(task_problems.len().min(5)) as u8;
        return PillarScore {
            pillar: "Eval Proof".to_string(),
            score,
            max_score: 15,
            summary: "no active skills or agents".to_string(),
        };
    }

    let mut backed_count = 0usize;
    let mut task_only_count = 0usize;
    let mut waived_count = 0usize;
    let mut uncovered_count = 0usize;
    let mut weighted_sum = 0.0f64;

    for item in active_items {
        let key = format!("{}/{}", item.asset_type.dir_name(), item.name);
        let has_result = results
            .iter()
            .any(|r| r.asset == key || r.asset == item.path);
        let has_task = tasks.iter().any(|t| t.asset == key || t.asset == item.path);

        if has_result {
            backed_count += 1;
            weighted_sum += 1.0;
        } else if has_task {
            task_only_count += 1;
            weighted_sum += 0.75;
        } else if evals::is_asset_waived(ws, item.asset_type, &item.name) {
            waived_count += 1;
            weighted_sum += 0.75;
        } else {
            uncovered_count += 1;
            if uncovered_count <= 5 {
                actions.push(GuidedAction {
                    id: format!("generate-eval-task:{}", item.path),
                    priority: ActionPriority::High,
                    pillar: "Eval Proof".to_string(),
                    kind: GuidedActionKind::GenerateEvalTask,
                    title: format!("Add eval task for {}", item.path),
                    reason: "active asset has no eval task, result, or waiver".to_string(),
                    target_asset: Some(item.path.clone()),
                    cli_command: "perac evolve propose".to_string(),
                    auto_fixable: false,
                });
            }
        }
    }

    let pending_tasks: Vec<&EvalTask> = tasks
        .iter()
        .filter(|task| !task_has_recorded_result(task, results))
        .collect();

    for task in pending_tasks.iter().take(5) {
        actions.push(GuidedAction {
            id: format!("run-eval:{}", task.name),
            priority: ActionPriority::Medium,
            pillar: "Eval Proof".to_string(),
            kind: GuidedActionKind::RunEval,
            title: format!("Run eval task {}", task.name),
            reason: format!("eval task for {} has no recorded result yet", task.asset),
            target_asset: Some(task.asset.clone()),
            cli_command: format!("perac eval run {}", task.name),
            auto_fixable: false,
        });
    }

    if waived_count > 0 && uncovered_count == 0 && pending_tasks.is_empty() {
        actions.push(GuidedAction {
            id: "generate-eval-task:waivers".to_string(),
            priority: ActionPriority::Low,
            pillar: "Eval Proof".to_string(),
            kind: GuidedActionKind::GenerateEvalTask,
            title: "Replace eval waivers with benchmark tasks".to_string(),
            reason: format!("{waived_count} active asset(s) rely on `evals: none` waivers"),
            target_asset: None,
            cli_command: "perac evolve propose".to_string(),
            auto_fixable: false,
        });
    }

    let base_score = ((weighted_sum / active_items.len() as f64) * 15.0).round() as usize;
    let penalty = pending_tasks.len().min(4) + task_problems.len().min(4);
    let score = base_score.saturating_sub(penalty).min(15) as u8;

    let summary = format!(
        "{backed_count} backed, {task_only_count} tasked, {waived_count} waived, {} pending run(s)",
        pending_tasks.len()
    );

    PillarScore {
        pillar: "Eval Proof".to_string(),
        score,
        max_score: 15,
        summary,
    }
}

fn score_utilization(
    ws: &Workspace,
    opts: &GuideOptions,
    actions: &mut Vec<GuidedAction>,
) -> PillarScore {
    if !opts.include_usage {
        return PillarScore {
            pillar: "Utilization".to_string(),
            score: 10,
            max_score: 10,
            summary: "transcripts not scanned".to_string(),
        };
    }

    let scan = usage::scan(
        ws,
        &UsageOptions {
            days: 0,
            source: UsageSource::All,
            roots: opts.usage_roots.clone(),
            now_ms: None,
        },
    );
    if scan.files == 0 {
        return PillarScore {
            pillar: "Utilization".to_string(),
            score: 10,
            max_score: 10,
            summary: "transcripts not scanned".to_string(),
        };
    }

    let cards: Vec<PruneCard> = prune::scorecard(ws, &scan, opts.stale_days, None);
    let active_cards = cards
        .iter()
        .filter(|c| c.status != Status::Deprecated)
        .count();
    let deprecate_cards: Vec<&PruneCard> = cards
        .iter()
        .filter(|c| c.verdict == PruneVerdict::Deprecate)
        .collect();

    let deduction = if active_cards > 0 {
        ((deprecate_cards.len() as f64 / active_cards as f64) * 10.0).round() as u8
    } else {
        0
    };
    let score = 10u8.saturating_sub(deduction);

    for card in deprecate_cards.iter().take(5) {
        actions.push(GuidedAction {
            id: format!("deprecate-unused:{}", card.path),
            priority: ActionPriority::Medium,
            pillar: "Utilization".to_string(),
            kind: GuidedActionKind::DeprecateUnused,
            title: format!("Review unused asset {}", card.path),
            reason: format!(
                "{} across {} scanned transcript(s)",
                card.reason, scan.files
            ),
            target_asset: Some(card.path.clone()),
            cli_command: "perac prune".to_string(),
            auto_fixable: true,
        });
    }

    let summary = format!(
        "{} transcript file(s) scanned, {} deprecation candidate(s)",
        scan.files,
        deprecate_cards.len()
    );

    PillarScore {
        pillar: "Utilization".to_string(),
        score,
        max_score: 10,
        summary,
    }
}

fn task_has_recorded_result(task: &EvalTask, results: &[EvalResultSummary]) -> bool {
    results.iter().any(|res| {
        res.task == task.name
            || (res.recorded.is_empty() && res.task.starts_with(&format!("{}-", task.name)))
    })
}

fn extract_asset_from_message(msg: &str) -> Option<String> {
    let token = msg.split([':', ' ']).next()?.trim();
    if token.starts_with("skills/")
        || token.starts_with("agents/")
        || token.starts_with("plugins/")
        || token.starts_with("mcp/")
        || token == "INDEX.md"
    {
        Some(token.to_string())
    } else {
        None
    }
}

struct ActiveAssetCandidate {
    asset_type: AssetType,
    name: String,
    path: String,
    description: String,
    name_tokens: BTreeSet<String>,
    desc_tokens: BTreeSet<String>,
}

fn load_active_candidates(ws: &Workspace) -> Vec<ActiveAssetCandidate> {
    let table = IndexTable::load(ws).ok();
    let mut candidates = Vec::new();

    for asset in Catalog::assets(ws) {
        if !matches!(asset.asset_type, AssetType::Skill | AssetType::Agent) {
            continue;
        }
        if !Catalog::exists(ws, asset.asset_type, &asset.name) {
            continue;
        }
        if table.as_ref().and_then(|t| t.status_for(&asset.path)) == Some(Status::Deprecated) {
            continue;
        }

        let name_tokens = text::token_set(&asset.name.replace('-', " "));
        let desc_tokens = text::token_set(&asset.description);
        candidates.push(ActiveAssetCandidate {
            asset_type: asset.asset_type,
            name: asset.name,
            path: asset.path,
            description: asset.description,
            name_tokens,
            desc_tokens,
        });
    }

    candidates.sort_by(|a, b| a.path.cmp(&b.path));
    candidates
}

fn match_plugins_for_recommendations(ws: &Workspace, recs: &[AssetRecommendation]) -> Vec<String> {
    if recs.is_empty() {
        return Vec::new();
    }

    let top_keys: BTreeSet<(AssetType, String)> = recs
        .iter()
        .take(5)
        .map(|r| (r.asset_type, r.name.clone()))
        .collect();

    let mut matched: Vec<(usize, String)> = Vec::new();
    for bundle in plugins::list(ws) {
        if bundle.status == Status::Deprecated {
            continue;
        }
        let mut overlap = 0usize;
        for raw in &bundle.skills {
            if let Some(name) = normalize_and_validate_entry(ws, AssetType::Skill, raw)
                && top_keys.contains(&(AssetType::Skill, name))
            {
                overlap += 1;
            }
        }
        for raw in &bundle.agents {
            if let Some(name) = normalize_and_validate_entry(ws, AssetType::Agent, raw)
                && top_keys.contains(&(AssetType::Agent, name))
            {
                overlap += 1;
            }
        }
        if overlap > 0 {
            matched.push((overlap, bundle.name));
        }
    }

    matched.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    matched.into_iter().map(|(_, name)| name).collect()
}

struct PhaseSpec {
    phase: &'static str,
    cues: &'static [&'static str],
}

const WORKFLOW_PHASES: &[PhaseSpec] = &[
    PhaseSpec {
        phase: "frame",
        cues: &[
            "frame",
            "problem",
            "vague",
            "unclear",
            "scope",
            "goal",
            "goals",
            "requirement",
            "requirements",
            "clarify",
            "diverge",
            "approach",
            "approaches",
        ],
    },
    PhaseSpec {
        phase: "design",
        cues: &[
            "design",
            "architecture",
            "architect",
            "adr",
            "contract",
            "api",
            "schema",
            "boundary",
            "interface",
            "ui",
            "ux",
            "layout",
            "screen",
            "component",
            "experiment",
            "prototype",
        ],
    },
    PhaseSpec {
        phase: "plan",
        cues: &[
            "plan",
            "planning",
            "roadmap",
            "step",
            "steps",
            "breakdown",
            "milestone",
            "migrate",
            "migration",
            "sequence",
            "order",
        ],
    },
    PhaseSpec {
        phase: "test & debug",
        cues: &[
            "test",
            "tests",
            "testing",
            "tdd",
            "debug",
            "debugging",
            "bug",
            "bugs",
            "reproduce",
            "fix",
            "broken",
            "failing",
            "crash",
            "profile",
            "profiling",
            "slow",
            "latency",
            "performance",
            "simplify",
            "refactor",
        ],
    },
    PhaseSpec {
        phase: "security & review",
        cues: &[
            "security",
            "audit",
            "vulnerability",
            "vulnerabilities",
            "auth",
            "review",
            "reviewing",
            "diff",
            "diffs",
            "pull",
            "branch",
            "triage",
            "feedback",
            "check",
        ],
    },
    PhaseSpec {
        phase: "release",
        cues: &[
            "release",
            "ship",
            "shipping",
            "changelog",
            "notes",
            "deploy",
            "publish",
            "version",
            "incident",
            "postmortem",
        ],
    },
];

fn synthesize_workflow(task: &str, candidates: &[ActiveAssetCandidate]) -> Vec<WorkflowStep> {
    if candidates.is_empty() {
        return Vec::new();
    }

    let raw_words: BTreeSet<String> = task
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    if raw_words.is_empty() {
        return Vec::new();
    }

    let mut triggered_phases: Vec<(&PhaseSpec, Vec<String>)> = Vec::new();
    for spec in WORKFLOW_PHASES {
        let matched: Vec<String> = spec
            .cues
            .iter()
            .filter(|cue| raw_words.contains(**cue))
            .map(|cue| (*cue).to_string())
            .collect();
        if !matched.is_empty() {
            triggered_phases.push((spec, matched));
        }
    }

    if triggered_phases.len() < 2 {
        return Vec::new();
    }

    let mut used_paths = HashSet::new();
    let mut steps = Vec::new();

    for (spec, matched_cues) in triggered_phases {
        let matched_tokens: BTreeSet<String> = text::token_set(&matched_cues.join(" "));
        let all_phase_tokens: BTreeSet<String> = text::token_set(&spec.cues.join(" "));

        let mut best: Option<(f64, &ActiveAssetCandidate)> = None;
        for cand in candidates {
            if used_paths.contains(cand.path.as_str()) {
                continue;
            }
            let mut combined = cand.name_tokens.clone();
            combined.extend(cand.desc_tokens.iter().cloned());

            // Also include raw lowercase words from name/description so short tokens like `ui` or `api` match.
            let raw_asset_words: BTreeSet<String> = format!(
                "{} {}",
                cand.name.replace('-', " "),
                cand.description.to_lowercase()
            )
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect();

            let cue_hits = matched_cues
                .iter()
                .filter(|cue| raw_asset_words.contains(cue.as_str()))
                .count() as f64
                / matched_cues.len().max(1) as f64;
            let name_cue_hits = matched_cues
                .iter()
                .filter(|cue| {
                    cand.name
                        .split('-')
                        .any(|part| part.eq_ignore_ascii_case(cue.as_str()))
                })
                .count() as f64
                / matched_cues.len().max(1) as f64;

            let tok_cov = text::coverage(&matched_tokens, &combined);
            let phase_cov = text::coverage(&all_phase_tokens, &combined);
            let score = name_cue_hits * 3.0 + cue_hits * 2.0 + tok_cov + phase_cov * 0.5;
            if score <= 0.0 {
                continue;
            }
            let skill_bonus = if cand.asset_type == AssetType::Skill {
                0.05
            } else {
                0.0
            };
            let total = score + skill_bonus;

            let replace = match best {
                None => true,
                Some((best_score, best_cand)) => {
                    total > best_score || (total == best_score && cand.path < best_cand.path)
                }
            };
            if replace {
                best = Some((total, cand));
            }
        }

        if let Some((_, chosen)) = best {
            used_paths.insert(chosen.path.as_str());
            steps.push(WorkflowStep {
                step: steps.len() + 1,
                phase: spec.phase.to_string(),
                asset_path: chosen.path.clone(),
                reason: format!("Covers {} phase ({})", spec.phase, matched_cues.join(", ")),
            });
        }
    }

    if steps.len() < 2 { Vec::new() } else { steps }
}
