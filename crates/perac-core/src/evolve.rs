use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use walkdir::WalkDir;

use crate::evals;
use crate::harness::HarnessKind;
use crate::provider::{GenerateRequest, LlmProvider};
use crate::route::{self, ActiveCandidate, RouteCase, strip_code_fences};
use crate::scaffold::derive_route_trigger;
use crate::usage::{
    UsageSource, days_cutoff_ms, extract_timestamp_ms, resolve_transcript_roots, system_time_ms,
};
use crate::{
    AssetType, BudgetItem, Catalog, IndexTable, PeracError, Status, Workspace, budget, text,
};

const EVOLUTION_DIR: &str = ".perac-evolution";
const EVOLVED_ROUTES_FILE: &str = "evals/routes/evolved.md";
const DEFAULT_COLLISION_THRESHOLD: f64 = 0.5;
const DEFAULT_MAX_PROPOSALS: usize = 10;
const DEFAULT_TIMEOUT_SECS: u64 = 120;
const GAP_COVERAGE_THRESHOLD: f64 = 0.45;
const MIN_PROMPT_CHARS: usize = 12;
const ACCURACY_EPS: f64 = 1e-9;

static EVO_SEQ: AtomicU64 = AtomicU64::new(1);
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

const GENERIC_HEADINGS: &[&str] = &[
    "when to use",
    "process",
    "steps",
    "output",
    "rules",
    "pitfalls",
    "role",
    "overview",
    "notes",
    "examples",
    "context",
    "inputs",
    "outputs",
];

/// Configuration for [`mine_gaps`].
#[derive(Debug, Clone)]
pub struct GapMineOptions {
    pub source: UsageSource,
    pub roots: BTreeMap<HarnessKind, PathBuf>,
    pub min_count: usize,
    pub max_gaps: usize,
    pub days: u64,
}

impl Default for GapMineOptions {
    fn default() -> Self {
        Self {
            source: UsageSource::All,
            roots: BTreeMap::new(),
            min_count: 3,
            max_gaps: 10,
            days: 90,
        }
    }
}

/// Recurring user prompt cluster not well covered by active workspace assets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillGap {
    pub cluster: String,
    pub occurrences: usize,
    pub sample_prompts: Vec<String>,
    pub nearest_asset: Option<String>,
    pub nearest_score: f64,
    pub suggested_name: String,
    pub suggested_description: String,
}

/// Summary returned by [`mine_gaps`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GapReport {
    pub scanned_files: usize,
    pub extracted_prompts: usize,
    pub gaps: Vec<SkillGap>,
}

/// Kind of self-evolution proposal emitted by [`propose`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProposalKind {
    RewriteDescription,
    CreateEvalTask,
    AddRouteCases,
}

/// Before/after lexical routing accuracy and collision metrics for a proposal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposalMetrics {
    pub before_accuracy: Option<f64>,
    pub after_accuracy: Option<f64>,
    pub before_collisions: usize,
    pub after_collisions: usize,
}

/// Concrete workspace improvement proposed by [`propose`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvolutionProposal {
    pub id: String,
    pub kind: ProposalKind,
    pub asset_path: String,
    pub target_file: String,
    pub title: String,
    pub rationale: String,
    pub before_text: Option<String>,
    pub after_text: String,
    pub metrics: ProposalMetrics,
    pub verified_improvement: bool,
}

/// Configuration for [`propose`].
#[derive(Debug, Clone, Default)]
pub struct ProposeOptions {
    pub model: Option<String>,
    pub timeout_secs: u64,
    pub collision_threshold: f64,
    pub max_proposals: usize,
}

/// Proposed set of verified workspace evolutions and baseline measurements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvolutionPlan {
    pub provider: String,
    pub baseline_accuracy: Option<f64>,
    pub baseline_collisions: usize,
    pub proposals: Vec<EvolutionProposal>,
}

/// Pre-evolution file state snapshot stored for atomic rollback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSnapshot {
    pub rel_path: String,
    pub existed: bool,
    pub previous_content: Option<String>,
}

/// Persisted audit record under `.perac-evolution/<id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvolutionRecord {
    pub id: String,
    pub timestamp: String,
    pub summary: String,
    pub proposal_ids: Vec<String>,
    pub files_touched: Vec<String>,
    pub rolled_back: bool,
    pub snapshots: Vec<FileSnapshot>,
}

/// Result returned by [`apply`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvolutionApplyReport {
    pub apply: bool,
    pub record_id: Option<String>,
    pub applied_proposals: Vec<String>,
    pub touched_files: Vec<String>,
}

/// Result returned by [`rollback`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackReport {
    pub apply: bool,
    pub record_id: String,
    pub restored_files: Vec<String>,
    pub deleted_files: Vec<String>,
}

struct ActiveAssetDoc {
    path: String,
    doc_tokens: BTreeSet<String>,
}

struct ClusterBucket {
    prompts: Vec<String>,
    key_tokens: Vec<String>,
}

struct RawGapCandidate {
    occurrences: usize,
    cluster: String,
    prompts: Vec<String>,
    nearest_asset: Option<String>,
    nearest_score: f64,
    key_tokens: Vec<String>,
}

/// Scans Claude and Codex JSONL transcripts for recurring user prompt clusters
/// that have low lexical coverage against active workspace skills and agents.
pub fn mine_gaps(ws: &Workspace, opts: &GapMineOptions) -> GapReport {
    let now_ms = Utc::now().timestamp_millis();
    let cutoff_ms = (opts.days > 0).then(|| days_cutoff_ms(now_ms, opts.days));
    let (roots, _) = resolve_transcript_roots(opts.source, &opts.roots);

    let mut scanned_files = 0usize;
    let mut extracted_prompts = 0usize;
    let mut clusters: BTreeMap<String, ClusterBucket> = BTreeMap::new();
    let mut buf = Vec::with_capacity(4096);

    for root in roots {
        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(root).into_iter().filter_map(Result::ok) {
            if !entry.file_type().is_file() {
                continue;
            }
            let is_jsonl = entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl"));
            if !is_jsonl {
                continue;
            }

            scanned_files += 1;

            if let Some(cutoff) = cutoff_ms
                && let Ok(meta) = entry.metadata()
                && let Ok(modified) = meta.modified()
                && let Some(mtime_ms) = system_time_ms(modified)
                && mtime_ms < cutoff
            {
                continue;
            }

            let Ok(file) = File::open(entry.path()) else {
                continue;
            };
            let mut reader = BufReader::new(file);

            loop {
                buf.clear();
                let Ok(bytes_read) = reader.read_until(b'\n', &mut buf) else {
                    break;
                };
                if bytes_read == 0 {
                    break;
                }
                if buf.iter().all(|&b| b <= 32) {
                    continue;
                }

                let Ok(val) = serde_json::from_slice::<Value>(&buf) else {
                    continue;
                };
                let line_time_ms = extract_timestamp_ms(&val);
                if let Some(cutoff) = cutoff_ms
                    && line_time_ms > 0
                    && line_time_ms < cutoff
                {
                    continue;
                }

                let Some(prompt) = extract_user_prompt(&val) else {
                    continue;
                };
                extracted_prompts += 1;

                let ordered = text::ordered_tokens(&prompt);
                if ordered.is_empty() {
                    continue;
                }
                let key_tokens: Vec<String> = ordered.into_iter().take(2).collect();
                let cluster_key = key_tokens.join(" ");

                let bucket = clusters
                    .entry(cluster_key)
                    .or_insert_with(|| ClusterBucket {
                        prompts: Vec::new(),
                        key_tokens,
                    });
                bucket.prompts.push(prompt);
            }
        }
    }

    let min_count = opts.min_count.max(1);
    let active_docs = load_active_asset_docs(ws);
    let mut used_names = collect_existing_asset_names(ws);

    let mut raw_gaps: Vec<RawGapCandidate> = Vec::new();

    for (cluster_key, bucket) in clusters {
        let occurrences = bucket.prompts.len();
        if occurrences < min_count {
            continue;
        }

        let query_tokens = cluster_query_tokens(&bucket.prompts, &bucket.key_tokens);
        if query_tokens.is_empty() {
            continue;
        }

        let mut best_path: Option<String> = None;
        let mut best_score = 0.0f64;

        for doc in &active_docs {
            let score = text::coverage(&query_tokens, &doc.doc_tokens)
                + text::jaccard(&query_tokens, &doc.doc_tokens);
            let replace = match best_path.as_deref() {
                None => true,
                Some(prev) => {
                    score > best_score || (score == best_score && doc.path.as_str() < prev)
                }
            };
            if replace {
                best_score = score;
                best_path = Some(doc.path.clone());
            }
        }

        if best_score < GAP_COVERAGE_THRESHOLD {
            let nearest_asset = if best_score > 0.0 { best_path } else { None };
            let rounded_score = ((best_score * 10_000.0).floor() / 10_000.0).min(0.4499);
            raw_gaps.push(RawGapCandidate {
                occurrences,
                cluster: cluster_key,
                prompts: bucket.prompts,
                nearest_asset,
                nearest_score: rounded_score,
                key_tokens: bucket.key_tokens,
            });
        }
    }

    raw_gaps.sort_by(|a, b| {
        b.occurrences
            .cmp(&a.occurrences)
            .then_with(|| a.cluster.cmp(&b.cluster))
    });
    raw_gaps.truncate(opts.max_gaps);

    let mut gaps = Vec::with_capacity(raw_gaps.len());
    for candidate in raw_gaps {
        let sample_prompts = deduplicated_samples(&candidate.prompts, 3);
        let suggested_name = allocate_unique_kebab_name(&candidate.key_tokens, &mut used_names);
        let suggested_description = build_gap_description(&candidate.cluster, &sample_prompts);

        gaps.push(SkillGap {
            cluster: candidate.cluster,
            occurrences: candidate.occurrences,
            sample_prompts,
            nearest_asset: candidate.nearest_asset,
            nearest_score: candidate.nearest_score,
            suggested_name,
            suggested_description,
        });
    }

    GapReport {
        scanned_files,
        extracted_prompts,
        gaps,
    }
}

/// Analyzes description collisions, lexical routing misses, missing eval tasks, and missing
/// route cases, returning verified proposals (offline or LLM-assisted).
pub fn propose(
    ws: &Workspace,
    opts: &ProposeOptions,
    provider: Option<&dyn LlmProvider>,
) -> Result<EvolutionPlan, PeracError> {
    let threshold = if opts.collision_threshold > 0.0 && opts.collision_threshold.is_finite() {
        opts.collision_threshold
    } else {
        DEFAULT_COLLISION_THRESHOLD
    };
    let max_proposals = if opts.max_proposals == 0 {
        DEFAULT_MAX_PROPOSALS
    } else {
        opts.max_proposals
    };
    let timeout_secs = if opts.timeout_secs == 0 {
        DEFAULT_TIMEOUT_SECS
    } else {
        opts.timeout_secs
    };

    let model = match (&provider, opts.model.as_deref()) {
        (Some(_), Some(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(PeracError::Validation("model cannot be empty".to_string()));
            }
            Some(trimmed)
        }
        (_, Some(raw)) => {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        }
        (_, None) => None,
    };

    let llm = provider.zip(model);
    let provider_label = match llm {
        Some((p, m)) => format!("{}:{m}", p.name()),
        None => "offline".to_string(),
    };

    let all_items = budget::measure(ws);
    let mut sim_items = budget::carried(&all_items);
    let baseline_collision_list = budget::collisions(&sim_items, threshold);
    let baseline_collisions = baseline_collision_list.len();

    let route_suite = route::load_cases(ws);
    let mut sim_route_cases = route_suite.cases.clone();
    let mut sim_route_prompt_tokens: Vec<BTreeSet<String>> = sim_route_cases
        .iter()
        .map(|c| text::token_set(&c.prompt))
        .collect();
    let mut sim_route_candidates = route::active_route_candidates(ws);

    let baseline_route = (!sim_route_cases.is_empty()).then(|| {
        route::score_lexical_candidates_with_tokens(
            "lexical".to_string(),
            &sim_route_candidates,
            &sim_route_cases,
            &sim_route_prompt_tokens,
        )
    });
    let baseline_accuracy = baseline_route.as_ref().map(|r| r.accuracy);

    let mut proposals = Vec::new();
    let mut rewritten_assets: HashSet<String> = HashSet::new();

    // 1. Collect RewriteDescription candidates from routing misses & collisions.
    let rewrite_candidates = gather_rewrite_targets(
        &sim_items,
        &baseline_collision_list,
        baseline_route.as_ref(),
    );

    let mut cur_collisions_list = baseline_collision_list;
    let mut cur_route_report = baseline_route;
    let mut sim_dirty = false;

    for target in rewrite_candidates {
        if proposals.len() >= max_proposals {
            break;
        }
        if rewritten_assets.contains(&target.asset_path) {
            continue;
        }

        let Some(item_idx) = sim_items.iter().position(|i| i.path == target.asset_path) else {
            continue;
        };
        let current_desc = sim_items[item_idx].description.clone();
        let asset_type = sim_items[item_idx].asset_type;
        let asset_name = sim_items[item_idx].name.clone();
        let entry_rel = Catalog::entry_of(asset_type, &asset_name);

        if sim_dirty {
            cur_collisions_list = budget::collisions(&sim_items, threshold);
            cur_route_report = (!sim_route_cases.is_empty()).then(|| {
                route::score_lexical_candidates_with_tokens(
                    "lexical".to_string(),
                    &sim_route_candidates,
                    &sim_route_cases,
                    &sim_route_prompt_tokens,
                )
            });
            sim_dirty = false;
        }

        let before_collisions_list = &cur_collisions_list;
        let before_collisions = before_collisions_list.len();
        let before_accuracy = cur_route_report.as_ref().map(|r| r.accuracy);

        let route_key = route_key_for(asset_type, &asset_name);
        let active_misses: Vec<String> = cur_route_report
            .as_ref()
            .map(|report| {
                report
                    .results
                    .iter()
                    .filter(|r| !r.ok && r.expected == route_key)
                    .map(|r| r.prompt.clone())
                    .collect()
            })
            .unwrap_or_default();

        let mut neighbor_paths: BTreeSet<String> = BTreeSet::new();
        for c in before_collisions_list {
            if c.a == target.asset_path {
                neighbor_paths.insert(c.b.clone());
            } else if c.b == target.asset_path {
                neighbor_paths.insert(c.a.clone());
            }
        }
        for conf_target in &target.confused_with {
            if let Some(mapped) = budget_path_for_route_key(&sim_items, conf_target) {
                neighbor_paths.insert(mapped);
            }
        }

        // Skip if neither currently colliding nor currently missing any route case.
        let currently_colliding = before_collisions_list
            .iter()
            .any(|c| c.a == target.asset_path || c.b == target.asset_path);
        if !currently_colliding && active_misses.is_empty() {
            continue;
        }

        let neighbor_descs: Vec<(String, String)> = sim_items
            .iter()
            .filter(|i| neighbor_paths.contains(&i.path))
            .map(|i| (i.path.clone(), i.description.clone()))
            .collect();

        let asset_body = read_asset_body(ws, &entry_rel);
        let sim_item_tokens: Vec<BTreeSet<String>> = sim_items
            .iter()
            .map(|i| text::token_set(&i.description))
            .collect();

        let candidate_result = if let Some((p, m)) = llm {
            let (new_desc, llm_rationale) = request_llm_rewrite(
                p,
                m,
                timeout_secs,
                &target.asset_path,
                &current_desc,
                &asset_body,
                &active_misses,
                &neighbor_descs,
            )?;

            let eval = evaluate_description_candidate(
                &sim_items,
                &sim_item_tokens,
                &sim_route_candidates,
                &sim_route_cases,
                &sim_route_prompt_tokens,
                &target.asset_path,
                &route_key,
                &new_desc,
                threshold,
                before_collisions,
                before_accuracy,
            );

            (eval.no_regression && new_desc != current_desc).then(|| {
                let rationale = if llm_rationale.is_empty() {
                    format_rewrite_rationale(
                        currently_colliding,
                        &active_misses,
                        before_collisions,
                        eval.after_collisions,
                        before_accuracy,
                        eval.after_accuracy,
                    )
                } else {
                    llm_rationale
                };
                (new_desc, rationale, eval)
            })
        } else {
            choose_best_offline_rewrite(
                &sim_items,
                &sim_item_tokens,
                &sim_route_candidates,
                &sim_route_cases,
                &sim_route_prompt_tokens,
                &target.asset_path,
                &route_key,
                &asset_name,
                &current_desc,
                &asset_body,
                &active_misses,
                &neighbor_descs,
                threshold,
                before_collisions,
                before_accuracy,
            )
            .map(|(desc, eval)| {
                let rationale = format_rewrite_rationale(
                    currently_colliding,
                    &active_misses,
                    before_collisions,
                    eval.after_collisions,
                    before_accuracy,
                    eval.after_accuracy,
                );
                (desc, rationale, eval)
            })
        };

        let Some((after_text, rationale, eval)) = candidate_result else {
            continue;
        };

        // Update in-memory simulation state so subsequent proposals account for this change.
        update_simulated_description(
            &mut sim_items,
            &mut sim_route_candidates,
            &target.asset_path,
            &route_key,
            &after_text,
        );
        sim_dirty = true;
        rewritten_assets.insert(target.asset_path.clone());

        proposals.push(EvolutionProposal {
            id: format!("rewrite-{}-{}", asset_type.as_str(), asset_name),
            kind: ProposalKind::RewriteDescription,
            asset_path: target.asset_path.clone(),
            target_file: entry_rel,
            title: format!("Sharpen description for {}", target.asset_path),
            rationale,
            before_text: Some(current_desc),
            after_text,
            metrics: ProposalMetrics {
                before_accuracy,
                after_accuracy: eval.after_accuracy,
                before_collisions,
                after_collisions: eval.after_collisions,
            },
            verified_improvement: eval.verified_improvement,
        });
    }

    if sim_dirty {
        cur_collisions_list = budget::collisions(&sim_items, threshold);
        cur_route_report = (!sim_route_cases.is_empty()).then(|| {
            route::score_lexical_candidates_with_tokens(
                "lexical".to_string(),
                &sim_route_candidates,
                &sim_route_cases,
                &sim_route_prompt_tokens,
            )
        });
    }

    let cur_collisions = cur_collisions_list.len();
    let mut cur_accuracy = cur_route_report.as_ref().map(|r| r.accuracy);

    // 2. CreateEvalTask for active skills/agents without any eval task file.
    if proposals.len() < max_proposals {
        let task_set = evals::load_tasks(ws);
        let tasked_assets: BTreeSet<String> =
            task_set.tasks.iter().map(|t| t.asset.clone()).collect();

        let mut sorted_assets = sim_items.clone();
        sorted_assets.sort_by(|a, b| a.path.cmp(&b.path));
        let mut allocated_task_paths = HashSet::new();

        for item in &sorted_assets {
            if proposals.len() >= max_proposals {
                break;
            }
            let route_key = route_key_for(item.asset_type, &item.name);
            if tasked_assets.contains(&route_key)
                || evals::is_asset_waived(ws, item.asset_type, &item.name)
            {
                continue;
            }
            let Some(target_file) =
                allocate_eval_task_path(ws, item.asset_type, &item.name, &mut allocated_task_paths)
            else {
                continue;
            };

            let entry_rel = Catalog::entry_of(item.asset_type, &item.name);
            let body = read_asset_body(ws, &entry_rel);
            let content = if let Some((p, m)) = llm {
                request_llm_eval_task(
                    p,
                    m,
                    timeout_secs,
                    &item.name,
                    &route_key,
                    &item.description,
                    &body,
                )?
            } else {
                synthesize_offline_eval_task(&item.name, &route_key, &item.description, &body)
            };

            proposals.push(EvolutionProposal {
                id: format!("eval-{}-{}", item.asset_type.as_str(), item.name),
                kind: ProposalKind::CreateEvalTask,
                asset_path: item.path.clone(),
                target_file,
                title: format!("Create eval task for {}", item.path),
                rationale: format!(
                    "{} has no eval task under evals/tasks/ to verify behavior against baseline.",
                    item.path
                ),
                before_text: None,
                after_text: content,
                metrics: ProposalMetrics {
                    before_accuracy: cur_accuracy,
                    after_accuracy: cur_accuracy,
                    before_collisions: cur_collisions,
                    after_collisions: cur_collisions,
                },
                verified_improvement: true,
            });
        }
    }

    // 3. AddRouteCases for active skills/agents not yet targeted by any route case.
    if proposals.len() < max_proposals {
        let targeted: BTreeSet<String> =
            sim_route_cases.iter().map(|c| c.expected.clone()).collect();

        let mut sorted_assets = sim_items.clone();
        sorted_assets.sort_by(|a, b| a.path.cmp(&b.path));

        for item in &sorted_assets {
            if proposals.len() >= max_proposals {
                break;
            }
            let route_key = route_key_for(item.asset_type, &item.name);
            if targeted.contains(&route_key) {
                continue;
            }

            let Some(prompt) = synthesize_verified_route_prompt(
                &item.name,
                &item.description,
                &route_key,
                &sim_route_candidates,
            ) else {
                continue;
            };

            let before_acc = cur_accuracy;
            let prompt_tokens = text::token_set(&prompt);
            sim_route_cases.push(RouteCase {
                file: EVOLVED_ROUTES_FILE.to_string(),
                prompt: prompt.clone(),
                expected: route_key.clone(),
            });
            sim_route_prompt_tokens.push(prompt_tokens);
            let after_val = route::lexical_accuracy_with_tokens(
                &sim_route_cases,
                &sim_route_prompt_tokens,
                &sim_route_candidates,
            );
            cur_accuracy = Some(after_val);
            let after_acc = Some(after_val);

            proposals.push(EvolutionProposal {
                id: format!("route-{}-{}", item.asset_type.as_str(), item.name),
                kind: ProposalKind::AddRouteCases,
                asset_path: item.path.clone(),
                target_file: EVOLVED_ROUTES_FILE.to_string(),
                title: format!("Add routing regression case for {}", item.path),
                rationale: format!(
                    "{} is not covered by any case in evals/routes/ — verified lexical routing matches cleanly.",
                    item.path
                ),
                before_text: None,
                after_text: format!("- {prompt} -> {route_key}"),
                metrics: ProposalMetrics {
                    before_accuracy: before_acc,
                    after_accuracy: after_acc,
                    before_collisions: cur_collisions,
                    after_collisions: cur_collisions,
                },
                verified_improvement: true,
            });
        }
    }

    Ok(EvolutionPlan {
        provider: provider_label,
        baseline_accuracy,
        baseline_collisions,
        proposals,
    })
}

/// Applies proposals to the workspace with full pre-mutation snapshots and atomic audit log.
///
/// Dry-run by default (`apply == false`): computes exact `touched_files` without creating or
/// mutating any files (including `.perac-evolution/`).
pub fn apply(
    ws: &Workspace,
    proposals: &[EvolutionProposal],
    apply: bool,
) -> Result<EvolutionApplyReport, PeracError> {
    if proposals.is_empty() {
        return Ok(EvolutionApplyReport {
            apply,
            record_id: None,
            applied_proposals: Vec::new(),
            touched_files: Vec::new(),
        });
    }

    let mut staged: BTreeMap<String, String> = BTreeMap::new();
    let mut disk_cache: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut applied_proposals = Vec::new();

    for proposal in proposals {
        let target_abs = ws.confine(&proposal.target_file)?;
        let target_rel = ws.rel(&target_abs);
        validate_proposal_target(proposal, &target_rel)?;

        match proposal.kind {
            ProposalKind::RewriteDescription => {
                let new_desc = sanitize_single_line(&proposal.after_text);
                if new_desc.is_empty() {
                    return Err(PeracError::Validation(format!(
                        "proposal {} has empty description",
                        proposal.id
                    )));
                }
                let prefix: String = new_desc.chars().take(8).collect();
                if !prefix.eq_ignore_ascii_case("use when") {
                    return Err(PeracError::Validation(format!(
                        "proposal {} description must start with \"Use when\"",
                        proposal.id
                    )));
                }

                let existing = load_staged_or_disk(ws, &target_rel, &staged, &mut disk_cache)?
                    .ok_or_else(|| {
                        PeracError::Validation(format!(
                            "proposal {} target file \"{target_rel}\" does not exist",
                            proposal.id
                        ))
                    })?;

                let updated = replace_frontmatter_description(&existing, &new_desc, &target_rel)?;
                staged.insert(target_rel.clone(), updated);

                let index_rel = "INDEX.md".to_string();
                if let Some(index_text) =
                    load_staged_or_disk(ws, &index_rel, &staged, &mut disk_cache)?
                {
                    let mut table = IndexTable::parse(&index_text);
                    let mut updated_index = table.set_description(&proposal.asset_path, &new_desc);
                    if !updated_index
                        && proposal.asset_path.starts_with("agents/")
                        && !proposal.asset_path.ends_with(".md")
                    {
                        updated_index = table
                            .set_description(&format!("{}.md", proposal.asset_path), &new_desc);
                    }
                    if updated_index {
                        staged.insert(index_rel, table.render());
                    }
                }
                applied_proposals.push(proposal.id.clone());
            }
            ProposalKind::CreateEvalTask => {
                if staged.contains_key(&target_rel) || fs::symlink_metadata(&target_abs).is_ok() {
                    return Err(PeracError::Validation(format!(
                        "eval task \"{target_rel}\" already exists"
                    )));
                }
                if proposal.after_text.trim().is_empty() {
                    return Err(PeracError::Validation(format!(
                        "proposal {} has empty eval task content",
                        proposal.id
                    )));
                }
                load_staged_or_disk(ws, &target_rel, &staged, &mut disk_cache)?;
                let mut content = proposal.after_text.replace("\r\n", "\n");
                if !content.ends_with('\n') {
                    content.push('\n');
                }
                staged.insert(target_rel, content);
                applied_proposals.push(proposal.id.clone());
            }
            ProposalKind::AddRouteCases => {
                let existing = load_staged_or_disk(ws, &target_rel, &staged, &mut disk_cache)?;
                if let Some(merged) = merge_route_cases(existing.as_deref(), &proposal.after_text) {
                    staged.insert(target_rel, merged);
                    applied_proposals.push(proposal.id.clone());
                }
            }
        }
    }

    let touched_files: Vec<String> = staged.keys().cloned().collect();
    if !apply || touched_files.is_empty() {
        return Ok(EvolutionApplyReport {
            apply,
            record_id: None,
            applied_proposals,
            touched_files,
        });
    }

    let mut snapshots = Vec::with_capacity(touched_files.len());
    for rel_path in &touched_files {
        let prev = disk_cache.get(rel_path).cloned().flatten();
        snapshots.push(FileSnapshot {
            rel_path: rel_path.clone(),
            existed: prev.is_some(),
            previous_content: prev,
        });
    }

    let evo_dir = ws.confine(EVOLUTION_DIR)?;
    fs::create_dir_all(&evo_dir)?;

    let now = Utc::now();
    let record_id = next_record_id(&evo_dir, now.format("%Y%m%d-%H%M%S").to_string());
    let mut record = EvolutionRecord {
        id: record_id.clone(),
        timestamp: now.to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        summary: build_apply_summary(&applied_proposals, &touched_files),
        proposal_ids: applied_proposals.clone(),
        files_touched: touched_files.clone(),
        rolled_back: false,
        snapshots: snapshots.clone(),
    };

    let record_rel = format!("{EVOLUTION_DIR}/{record_id}.json");
    write_record_atomic(ws, &record_rel, &record)?;

    let mut written_paths: Vec<String> = Vec::new();
    for (rel_path, new_content) in &staged {
        let abs = ws.confine(rel_path)?;
        if let Some(parent) = abs.parent()
            && let Err(err) = fs::create_dir_all(parent)
        {
            rollback_written_subset(ws, &snapshots, &written_paths);
            record.rolled_back = true;
            let _ = write_record_atomic(ws, &record_rel, &record);
            return Err(PeracError::Io(err));
        }
        if let Err(err) = fs::write(&abs, new_content) {
            rollback_written_subset(ws, &snapshots, &written_paths);
            record.rolled_back = true;
            let _ = write_record_atomic(ws, &record_rel, &record);
            return Err(PeracError::Io(err));
        }
        written_paths.push(rel_path.clone());
    }

    Ok(EvolutionApplyReport {
        apply: true,
        record_id: Some(record_id),
        applied_proposals,
        touched_files,
    })
}

/// Lists all recorded evolutions under `.perac-evolution/`, sorted newest-first.
pub fn history(ws: &Workspace) -> Result<Vec<EvolutionRecord>, PeracError> {
    let dir = ws.confine(EVOLUTION_DIR)?;
    if !dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut records = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        if name_str.starts_with('.') || !name_str.ends_with(".json") {
            continue;
        }
        let rel = format!("{EVOLUTION_DIR}/{name_str}");
        let abs = ws.confine(&rel)?;
        if !abs.is_file() {
            continue;
        }
        let text = fs::read_to_string(&abs)?;
        let record: EvolutionRecord = serde_json::from_str(&text)?;
        records.push(record);
    }

    records.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.id.cmp(&a.id)));
    Ok(records)
}

/// Reverts an applied [`EvolutionRecord`] by ID, restoring pre-evolution file contents
/// and removing files created during that evolution.
///
/// Dry-run unless `apply == true`.
pub fn rollback(ws: &Workspace, id: &str, apply: bool) -> Result<RollbackReport, PeracError> {
    validate_record_id(id)?;

    let record_rel = format!("{EVOLUTION_DIR}/{id}.json");
    let record_abs = ws.confine(&record_rel)?;
    if !record_abs.is_file() {
        return Err(PeracError::Validation(format!(
            "evolution record \"{id}\" not found"
        )));
    }

    let raw = fs::read_to_string(&record_abs)?;
    let mut record: EvolutionRecord = serde_json::from_str(&raw)?;
    if record.rolled_back {
        return Err(PeracError::Validation(format!(
            "evolution record \"{id}\" has already been rolled back"
        )));
    }

    let target_paths: HashSet<&str> = record.files_touched.iter().map(String::as_str).collect();
    let all_history = history(ws)?;
    let target_pos = all_history
        .iter()
        .position(|r| r.id == record.id)
        .ok_or_else(|| PeracError::Validation(format!("evolution record \"{id}\" not found")))?;
    let blocking: Vec<String> = all_history[..target_pos]
        .iter()
        .filter(|other| {
            !other.rolled_back
                && other
                    .files_touched
                    .iter()
                    .any(|p| target_paths.contains(p.as_str()))
        })
        .map(|other| other.id.clone())
        .collect();
    if !blocking.is_empty() {
        return Err(PeracError::Validation(format!(
            "cannot roll back \"{id}\" while newer active evolution(s) {} touched overlapping file(s) — roll back newer evolution(s) first",
            blocking.join(", ")
        )));
    }

    let mut restored_files = Vec::new();
    let mut deleted_files = Vec::new();

    for snap in &record.snapshots {
        let _ = ws.confine(&snap.rel_path)?;
        if snap.existed {
            if snap.previous_content.is_none() {
                return Err(PeracError::Validation(format!(
                    "evolution record \"{id}\" snapshot for \"{}\" is missing previous content",
                    snap.rel_path
                )));
            }
            restored_files.push(snap.rel_path.clone());
        } else {
            deleted_files.push(snap.rel_path.clone());
        }
    }

    if !apply {
        return Ok(RollbackReport {
            apply: false,
            record_id: id.to_string(),
            restored_files,
            deleted_files,
        });
    }

    for snap in &record.snapshots {
        let abs = ws.confine(&snap.rel_path)?;
        if snap.existed {
            if let Some(parent) = abs.parent() {
                fs::create_dir_all(parent)?;
            }
            let content = snap.previous_content.as_deref().unwrap_or_default();
            fs::write(&abs, content)?;
        } else if fs::symlink_metadata(&abs).is_ok() {
            fs::remove_file(&abs)?;
        }
    }

    record.rolled_back = true;
    write_record_atomic(ws, &record_rel, &record)?;

    Ok(RollbackReport {
        apply: true,
        record_id: id.to_string(),
        restored_files,
        deleted_files,
    })
}

// ---------------------------------------------------------------------------
// Transcript prompt extraction & gap helpers
// ---------------------------------------------------------------------------

fn extract_user_prompt(val: &Value) -> Option<String> {
    let raw = match val.get("type").and_then(Value::as_str) {
        Some("user") => {
            if val.get("isMeta").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let msg = val.get("message").and_then(Value::as_object)?;
            if let Some(role) = msg.get("role").and_then(Value::as_str)
                && role != "user"
            {
                return None;
            }
            extract_text_from_content(msg.get("content")?)?
        }
        Some("message") => {
            if val.get("role").and_then(Value::as_str) == Some("user") {
                val.get("content")
                    .and_then(extract_text_from_content)
                    .or_else(|| val.get("text").and_then(Value::as_str).map(str::to_string))?
            } else if let Some(payload) = val.get("payload").and_then(Value::as_object)
                && payload.get("role").and_then(Value::as_str) == Some("user")
            {
                payload
                    .get("content")
                    .and_then(extract_text_from_content)
                    .or_else(|| {
                        payload
                            .get("text")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })?
            } else {
                return None;
            }
        }
        Some("response_item") => {
            let payload = val.get("payload").and_then(Value::as_object)?;
            if payload.get("type").and_then(Value::as_str) != Some("message")
                || payload.get("role").and_then(Value::as_str) != Some("user")
            {
                return None;
            }
            payload
                .get("content")
                .and_then(extract_text_from_content)
                .or_else(|| {
                    payload
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })?
        }
        _ => return None,
    };

    clean_user_prompt(&raw)
}

fn extract_text_from_content(content: &Value) -> Option<String> {
    match content {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => {
            let mut parts = Vec::new();
            for item in items {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                if let Some(kind) = obj.get("type").and_then(Value::as_str)
                    && !matches!(kind, "text" | "input_text")
                {
                    continue;
                }
                if let Some(text) = obj
                    .get("text")
                    .and_then(Value::as_str)
                    .or_else(|| obj.get("content").and_then(Value::as_str))
                {
                    parts.push(text.to_string());
                }
            }
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        _ => None,
    }
}

fn clean_user_prompt(raw: &str) -> Option<String> {
    let stripped = strip_system_reminders(raw);
    let normalized = sanitize_single_line(&stripped);
    if normalized.is_empty()
        || normalized.starts_with('/')
        || normalized.starts_with("<command-")
        || normalized.starts_with("<local-command-")
        || normalized.starts_with("[Request interrupted")
        || normalized.chars().count() < MIN_PROMPT_CHARS
    {
        return None;
    }
    Some(normalized)
}

fn strip_system_reminders(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(start_idx) = find_ascii_case_insensitive(rest, "<system-reminder>") {
        out.push_str(&rest[..start_idx]);
        let after_open = &rest[start_idx + "<system-reminder>".len()..];
        if let Some(end_idx) = find_ascii_case_insensitive(after_open, "</system-reminder>") {
            rest = &after_open[end_idx + "</system-reminder>".len()..];
        } else {
            // Unclosed reminder block — discard trailing reminder content.
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let h_bytes = haystack.as_bytes();
    let n_bytes = needle.as_bytes();
    if n_bytes.is_empty() || h_bytes.len() < n_bytes.len() {
        return None;
    }
    h_bytes
        .windows(n_bytes.len())
        .position(|w| w.eq_ignore_ascii_case(n_bytes))
}

fn load_active_asset_docs(ws: &Workspace) -> Vec<ActiveAssetDoc> {
    let table = IndexTable::load(ws).ok();
    let mut docs = Vec::new();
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
        let combined = format!("{} {}", asset.name.replace('-', " "), asset.description);
        docs.push(ActiveAssetDoc {
            path: asset.path,
            doc_tokens: text::token_set(&combined),
        });
    }
    docs.sort_by(|a, b| a.path.cmp(&b.path));
    docs
}

fn cluster_query_tokens(prompts: &[String], key_tokens: &[String]) -> BTreeSet<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for prompt in prompts {
        for tok in text::token_set(prompt) {
            *counts.entry(tok).or_insert(0) += 1;
        }
    }
    let threshold = prompts.len().div_ceil(2);
    let mut query: BTreeSet<String> = counts
        .into_iter()
        .filter(|(_, count)| *count >= threshold)
        .map(|(tok, _)| tok)
        .collect();
    for k in key_tokens {
        query.insert(k.clone());
    }
    query
}

fn deduplicated_samples(prompts: &[String], limit: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for prompt in prompts {
        if seen.insert(prompt.clone()) {
            out.push(truncate_chars(prompt, 200));
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

fn collect_existing_asset_names(ws: &Workspace) -> HashSet<String> {
    let mut names = HashSet::new();
    for &asset_type in AssetType::all() {
        for name in Catalog::names(ws, asset_type) {
            names.insert(name);
        }
    }
    names
}

fn allocate_unique_kebab_name(key_tokens: &[String], used: &mut HashSet<String>) -> String {
    let mut base = String::new();
    for token in key_tokens {
        let clean: String = token
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            .collect();
        if clean.is_empty() {
            continue;
        }
        if !base.is_empty() {
            base.push('-');
        }
        base.push_str(&clean);
    }

    let trimmed = base.trim_matches('-');
    let seed = if Catalog::is_valid_name(trimmed) {
        truncate_kebab(trimmed, 40)
    } else {
        "evolved-skill".to_string()
    };

    if used.insert(seed.clone()) {
        return seed;
    }

    let mut suffix = 2usize;
    loop {
        let candidate = format!("{seed}-{suffix}");
        if Catalog::is_valid_name(&candidate) && used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn truncate_kebab(s: &str, max_len: usize) -> String {
    let cut: String = s.chars().take(max_len).collect();
    let trimmed = cut.trim_end_matches('-');
    if trimmed.is_empty() {
        "evolved-skill".to_string()
    } else {
        trimmed.to_string()
    }
}

fn build_gap_description(cluster: &str, samples: &[String]) -> String {
    let topic = cluster.replace('-', " ");
    let base = if let Some(first) = samples.first() {
        let excerpt = truncate_chars(first, 120);
        format!("Use when handling recurring {topic} requests such as \"{excerpt}\".")
    } else {
        format!("Use when handling recurring {topic} workflows.")
    };
    sanitize_single_line(&base)
}

// ---------------------------------------------------------------------------
// Proposal generation & simulated verification helpers
// ---------------------------------------------------------------------------

struct RewriteTarget {
    asset_path: String,
    miss_count: usize,
    collision_count: usize,
    confused_with: BTreeSet<String>,
}

struct CandidateEval {
    after_accuracy: Option<f64>,
    after_collisions: usize,
    max_neighbor_sim: f64,
    no_regression: bool,
    verified_improvement: bool,
}

fn gather_rewrite_targets(
    items: &[BudgetItem],
    collisions: &[crate::Collision],
    route_report: Option<&route::RouteReport>,
) -> Vec<RewriteTarget> {
    let mut targets: BTreeMap<String, RewriteTarget> = BTreeMap::new();

    if let Some(report) = route_report {
        for res in &report.results {
            if res.ok {
                continue;
            }
            let Some(asset_path) = budget_path_for_route_key(items, &res.expected) else {
                continue;
            };
            let entry = targets
                .entry(asset_path.clone())
                .or_insert_with(|| RewriteTarget {
                    asset_path,
                    miss_count: 0,
                    collision_count: 0,
                    confused_with: BTreeSet::new(),
                });
            entry.miss_count += 1;
            if let Some(ref chosen) = res.chosen {
                entry.confused_with.insert(chosen.clone());
            }
        }
    }

    for col in collisions {
        for path in [&col.a, &col.b] {
            let entry = targets
                .entry(path.clone())
                .or_insert_with(|| RewriteTarget {
                    asset_path: path.clone(),
                    miss_count: 0,
                    collision_count: 0,
                    confused_with: BTreeSet::new(),
                });
            entry.collision_count += 1;
        }
    }

    let mut list: Vec<RewriteTarget> = targets.into_values().collect();
    list.sort_by(|a, b| {
        b.miss_count
            .cmp(&a.miss_count)
            .then_with(|| b.collision_count.cmp(&a.collision_count))
            .then_with(|| a.asset_path.cmp(&b.asset_path))
    });
    list
}

fn route_key_for(asset_type: AssetType, name: &str) -> String {
    format!("{}/{name}", asset_type.dir_name())
}

fn budget_path_for_route_key(items: &[BudgetItem], route_key: &str) -> Option<String> {
    items
        .iter()
        .find(|item| {
            route_key_for(item.asset_type, &item.name) == route_key || item.path == route_key
        })
        .map(|item| item.path.clone())
}

fn read_asset_body(ws: &Workspace, entry_rel: &str) -> String {
    let Ok(abs) = ws.confine(entry_rel) else {
        return String::new();
    };
    let Ok(raw) = fs::read_to_string(abs) else {
        return String::new();
    };
    let normalized = raw.replace("\r\n", "\n");
    let stripped = normalized.strip_prefix('\u{FEFF}').unwrap_or(&normalized);
    if let Some(after_start) = stripped.strip_prefix("---\n")
        && let Some(end_idx) = after_start.find("\n---\n")
    {
        return after_start[end_idx + 5..].trim().to_string();
    }
    if let Some(after_start) = stripped.strip_prefix("---\n")
        && let Some(end_idx) = after_start.find("\n---")
    {
        return after_start[end_idx + 4..].trim().to_string();
    }
    stripped.trim().to_string()
}

fn extract_markdown_headings(body: &str) -> Vec<String> {
    let mut headings = Vec::new();
    let mut in_fence = false;
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('#') {
            let heading = rest.trim_start_matches('#').trim();
            if heading.is_empty() {
                continue;
            }
            let lower = heading.to_ascii_lowercase();
            if !GENERIC_HEADINGS.contains(&lower.as_str()) {
                headings.push(heading.to_string());
            }
        }
    }
    headings
}

fn extract_distinctive_surface_terms(
    asset_name: &str,
    missed_prompts: &[String],
    body: &str,
    neighbor_tokens: &BTreeSet<String>,
) -> Vec<String> {
    let mut seen_folded: HashSet<String> = HashSet::new();
    let mut terms = Vec::new();

    let mut push_from_text = |text: &str| {
        for raw_piece in text.split(|c: char| !c.is_alphanumeric()) {
            let lower = raw_piece.to_ascii_lowercase();
            let Some(folded) = text::normalize_token(&lower) else {
                continue;
            };
            if neighbor_tokens.contains(folded) {
                continue;
            }
            if seen_folded.insert(folded.to_string()) {
                terms.push(lower);
            }
        }
    };

    for heading in extract_markdown_headings(body) {
        push_from_text(&heading);
    }

    let mut in_fence = false;
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.starts_with('#') {
            continue;
        }
        push_from_text(trimmed);
    }

    push_from_text(&asset_name.replace('-', " "));

    for prompt in missed_prompts {
        push_from_text(prompt);
    }
    terms
}

fn extract_non_overlapping_original_terms(
    current_desc: &str,
    neighbor_tokens: &BTreeSet<String>,
) -> Vec<String> {
    let mut seen_folded = HashSet::new();
    let mut out = Vec::new();
    for raw_piece in current_desc.split(|c: char| !c.is_alphanumeric()) {
        let lower = raw_piece.to_ascii_lowercase();
        let Some(folded) = text::normalize_token(&lower) else {
            continue;
        };
        if neighbor_tokens.contains(folded) {
            continue;
        }
        if seen_folded.insert(folded.to_string()) {
            out.push(lower);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn evaluate_description_candidate(
    sim_items: &[BudgetItem],
    sim_item_tokens: &[BTreeSet<String>],
    sim_route_candidates: &[ActiveCandidate],
    sim_route_cases: &[RouteCase],
    sim_route_prompt_tokens: &[BTreeSet<String>],
    asset_path: &str,
    route_key: &str,
    candidate_desc: &str,
    threshold: f64,
    before_collisions: usize,
    before_accuracy: Option<f64>,
) -> CandidateEval {
    let cand_tokens = text::token_set(candidate_desc);

    let mut after_collisions = 0usize;
    for i in 0..sim_items.len() {
        let tok_i = if sim_items[i].path == asset_path {
            &cand_tokens
        } else {
            &sim_item_tokens[i]
        };
        for j in (i + 1)..sim_items.len() {
            let tok_j = if sim_items[j].path == asset_path {
                &cand_tokens
            } else {
                &sim_item_tokens[j]
            };
            if text::jaccard(tok_i, tok_j) >= threshold {
                after_collisions += 1;
            }
        }
    }

    let max_neighbor_sim = sim_items
        .iter()
        .zip(sim_item_tokens.iter())
        .filter(|(i, _)| i.path != asset_path)
        .map(|(_, tok)| text::jaccard(&cand_tokens, tok))
        .fold(0.0f64, f64::max);

    let after_accuracy = if sim_route_cases.is_empty() {
        None
    } else {
        let mut trial_route = Vec::with_capacity(sim_route_candidates.len());
        for cand in sim_route_candidates {
            if cand.path == route_key {
                trial_route.push(ActiveCandidate {
                    path: cand.path.clone(),
                    description: candidate_desc.to_string(),
                    name_tokens: cand.name_tokens.clone(),
                    desc_tokens: cand_tokens.clone(),
                });
            } else {
                trial_route.push(ActiveCandidate {
                    path: cand.path.clone(),
                    description: cand.description.clone(),
                    name_tokens: cand.name_tokens.clone(),
                    desc_tokens: cand.desc_tokens.clone(),
                });
            }
        }
        Some(route::lexical_accuracy_with_tokens(
            sim_route_cases,
            sim_route_prompt_tokens,
            &trial_route,
        ))
    };

    let acc_non_regressing = match (before_accuracy, after_accuracy) {
        (Some(b), Some(a)) => a + ACCURACY_EPS >= b,
        _ => true,
    };
    let acc_improved = match (before_accuracy, after_accuracy) {
        (Some(b), Some(a)) => a > b + ACCURACY_EPS,
        _ => false,
    };

    let no_regression = after_collisions <= before_collisions && acc_non_regressing;
    let verified_improvement =
        no_regression && (after_collisions < before_collisions || acc_improved);

    CandidateEval {
        after_accuracy,
        after_collisions,
        max_neighbor_sim,
        no_regression,
        verified_improvement,
    }
}

#[allow(clippy::too_many_arguments)]
fn choose_best_offline_rewrite(
    sim_items: &[BudgetItem],
    sim_item_tokens: &[BTreeSet<String>],
    sim_route_candidates: &[ActiveCandidate],
    sim_route_cases: &[RouteCase],
    sim_route_prompt_tokens: &[BTreeSet<String>],
    asset_path: &str,
    route_key: &str,
    asset_name: &str,
    current_desc: &str,
    asset_body: &str,
    missed_prompts: &[String],
    neighbor_descs: &[(String, String)],
    threshold: f64,
    before_collisions: usize,
    before_accuracy: Option<f64>,
) -> Option<(String, CandidateEval)> {
    let mut neighbor_tokens = BTreeSet::new();
    for (_, desc) in neighbor_descs {
        neighbor_tokens.extend(text::token_set(desc));
    }

    let distinctive =
        extract_distinctive_surface_terms(asset_name, missed_prompts, asset_body, &neighbor_tokens);
    let non_overlap_orig = extract_non_overlapping_original_terms(current_desc, &neighbor_tokens);

    let mut candidates = Vec::new();
    let clean_orig = sanitize_single_line(current_desc)
        .trim_end_matches('.')
        .to_string();

    if !distinctive.is_empty() {
        let terms: Vec<String> = distinctive.iter().take(6).cloned().collect();
        candidates.push(format!("{clean_orig} — covers {}.", terms.join(", ")));
    }

    let mut focused_terms = Vec::new();
    let mut seen_focused = HashSet::new();
    for t in distinctive
        .iter()
        .take(6)
        .chain(non_overlap_orig.iter().take(4))
    {
        let folded = text::normalize_token(t).unwrap_or(t.as_str()).to_string();
        if seen_focused.insert(folded) {
            focused_terms.push(t.clone());
        }
    }
    if !focused_terms.is_empty() {
        candidates.push(format!("Use when handling {}.", focused_terms.join(", ")));
    }

    if distinctive.len() >= 2 {
        let top: Vec<String> = distinctive.iter().take(5).cloned().collect();
        candidates.push(format!("Use when working with {}.", top.join(", ")));
    }

    if !non_overlap_orig.is_empty() && distinctive.is_empty() {
        candidates.push(format!(
            "Use when handling {} tasks.",
            non_overlap_orig.join(", ")
        ));
    }

    let mut best: Option<(String, CandidateEval, bool)> = None;
    for (idx, cand_raw) in candidates.into_iter().enumerate() {
        let cand = truncate_chars(&sanitize_single_line(&cand_raw), 1024);
        if cand.is_empty() || cand == current_desc {
            continue;
        }
        let eval = evaluate_description_candidate(
            sim_items,
            sim_item_tokens,
            sim_route_candidates,
            sim_route_cases,
            sim_route_prompt_tokens,
            asset_path,
            route_key,
            &cand,
            threshold,
            before_collisions,
            before_accuracy,
        );
        if !eval.verified_improvement {
            continue;
        }

        let preserves_orig = idx == 0 && eval.max_neighbor_sim < threshold * 0.75;
        let replace = match &best {
            None => true,
            Some((_, prev_eval, prev_preserves)) => {
                let acc_cur = eval.after_accuracy.unwrap_or(0.0);
                let acc_prev = prev_eval.after_accuracy.unwrap_or(0.0);
                if acc_cur > acc_prev + ACCURACY_EPS {
                    true
                } else if (acc_cur - acc_prev).abs() <= ACCURACY_EPS {
                    if eval.after_collisions != prev_eval.after_collisions {
                        eval.after_collisions < prev_eval.after_collisions
                    } else if preserves_orig != *prev_preserves {
                        preserves_orig
                    } else {
                        eval.max_neighbor_sim < prev_eval.max_neighbor_sim
                    }
                } else {
                    false
                }
            }
        };
        if replace {
            best = Some((cand, eval, preserves_orig));
        }
    }

    best.map(|(desc, eval, _)| (desc, eval))
}

#[allow(clippy::too_many_arguments)]
fn request_llm_rewrite(
    provider: &dyn LlmProvider,
    model: &str,
    timeout_secs: u64,
    asset_path: &str,
    current_desc: &str,
    asset_body: &str,
    missed_prompts: &[String],
    neighbor_descs: &[(String, String)],
) -> Result<(String, String), PeracError> {
    let headings = extract_markdown_headings(asset_body);
    let headings_block = if headings.is_empty() {
        "(none)".to_string()
    } else {
        headings.join(", ")
    };
    let missed_block = if missed_prompts.is_empty() {
        "(none)".to_string()
    } else {
        missed_prompts
            .iter()
            .map(|p| format!("- {p}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let neighbors_block = if neighbor_descs.is_empty() {
        "(none)".to_string()
    } else {
        neighbor_descs
            .iter()
            .map(|(p, d)| format!("- {p}: {d}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let body_excerpt = truncate_chars(asset_body, 1200);

    let prompt = format!(
        "Rewrite the routing description for `{asset_path}` so it routes accurately and avoids colliding with neighbors.\n\
         Rules:\n\
         - Single line starting with \"Use when \"\n\
         - Incorporate distinguishing terms from the asset headings/body and missed prompts\n\
         - Drop generic terms shared with colliding neighbors\n\
         - Respond with strict JSON only: {{\"description\": \"Use when ...\", \"rationale\": \"...\"}}\n\n\
         Current description: {current_desc}\n\
         Asset headings: {headings_block}\n\
         Missed routing prompts:\n{missed_block}\n\
         Colliding or confused neighbor descriptions:\n{neighbors_block}\n\
         Asset body excerpt:\n{body_excerpt}"
    );

    let raw = provider.generate(&GenerateRequest {
        model: model.to_string(),
        system: None,
        prompt,
        json_mode: true,
        timeout_secs,
    })?;

    let stripped = strip_code_fences(&raw);
    let parsed: LlmRewritePayload = serde_json::from_str(stripped).map_err(|err| {
        PeracError::Provider(format!(
            "invalid JSON from model \"{model}\" for {asset_path} description rewrite: {err}"
        ))
    })?;

    let desc = normalize_use_when_description(&parsed.description).ok_or_else(|| {
        PeracError::Provider(format!(
            "invalid JSON from model \"{model}\": empty \"description\" field"
        ))
    })?;
    let rationale = sanitize_single_line(&parsed.rationale.unwrap_or_default());
    Ok((desc, rationale))
}

#[derive(Deserialize)]
struct LlmRewritePayload {
    description: String,
    #[serde(default)]
    rationale: Option<String>,
}

fn normalize_use_when_description(raw: &str) -> Option<String> {
    let clean = sanitize_single_line(raw);
    if clean.is_empty() {
        return None;
    }
    let prefix: String = clean.chars().take(8).collect();
    let normalized = if prefix.eq_ignore_ascii_case("use when") {
        let rest = clean.get(prefix.len()..).unwrap_or("").trim_start();
        if rest.is_empty() {
            return None;
        }
        format!("Use when {rest}")
    } else {
        format!("Use when {clean}")
    };
    Some(truncate_chars(&normalized, 1024))
}

fn request_llm_eval_task(
    provider: &dyn LlmProvider,
    model: &str,
    timeout_secs: u64,
    asset_name: &str,
    route_key: &str,
    description: &str,
    asset_body: &str,
) -> Result<String, PeracError> {
    let body_excerpt = truncate_chars(asset_body, 1200);
    let prompt = format!(
        "Create a concise evaluation task for `{route_key}`.\n\
         Respond with strict JSON only: {{\"prompt\": \"...\", \"criteria\": [\"...\", \"...\"]}}\n\n\
         Description: {description}\n\
         Asset excerpt:\n{body_excerpt}"
    );

    let raw = provider.generate(&GenerateRequest {
        model: model.to_string(),
        system: None,
        prompt,
        json_mode: true,
        timeout_secs,
    })?;

    let stripped = strip_code_fences(&raw);
    let parsed: LlmEvalTaskPayload = serde_json::from_str(stripped).map_err(|err| {
        PeracError::Provider(format!(
            "invalid JSON from model \"{model}\" for {route_key} eval task: {err}"
        ))
    })?;

    let task_prompt = parsed.prompt.trim();
    if task_prompt.is_empty() {
        return Err(PeracError::Provider(format!(
            "invalid JSON from model \"{model}\": empty \"prompt\" field"
        )));
    }
    let criteria: Vec<String> = parsed
        .criteria
        .into_iter()
        .map(|c| sanitize_single_line(&c))
        .filter(|c| !c.is_empty())
        .collect();
    if criteria.is_empty() {
        return Err(PeracError::Provider(format!(
            "invalid JSON from model \"{model}\": empty \"criteria\" list"
        )));
    }

    Ok(render_eval_task_markdown(
        asset_name,
        route_key,
        task_prompt,
        &criteria,
    ))
}

#[derive(Deserialize)]
struct LlmEvalTaskPayload {
    prompt: String,
    criteria: Vec<String>,
}

fn synthesize_offline_eval_task(
    asset_name: &str,
    route_key: &str,
    description: &str,
    asset_body: &str,
) -> String {
    let trigger = derive_route_trigger(asset_name, description);
    let headings = extract_markdown_headings(asset_body);

    let prompt =
        format!("Apply the {asset_name} workflow to a concrete workspace scenario: {trigger}.");

    let mut criteria = vec![
        format!("Directly addresses the scoped trigger ({trigger}) with concrete steps."),
        "Reports only verified observations, paths, and outputs without inventing details."
            .to_string(),
    ];
    if let Some(first_heading) = headings.first() {
        criteria.push(format!(
            "Covers the `{first_heading}` stage defined in {asset_name}."
        ));
    }

    render_eval_task_markdown(asset_name, route_key, &prompt, &criteria)
}

fn render_eval_task_markdown(
    asset_name: &str,
    route_key: &str,
    prompt: &str,
    criteria: &[String],
) -> String {
    let criteria_lines = criteria
        .iter()
        .map(|c| format!("- {}", c.trim_start_matches("- ").trim()))
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        "---\n\
         asset: {route_key}\n\
         repeats: 1\n\
         ---\n\n\
         # Task: {asset_name}\n\n\
         ## Prompt\n\n\
         {}\n\n\
         ## Pass criteria\n\n\
         {criteria_lines}\n",
        prompt.trim()
    )
}

fn allocate_eval_task_path(
    ws: &Workspace,
    asset_type: AssetType,
    name: &str,
    allocated: &mut HashSet<String>,
) -> Option<String> {
    let default_rel = format!("evals/tasks/{name}.md");
    if !allocated.contains(&default_rel) && ws.confine(&default_rel).is_ok_and(|p| !p.exists()) {
        allocated.insert(default_rel.clone());
        return Some(default_rel);
    }
    let typed_rel = format!("evals/tasks/{}-{name}.md", asset_type.as_str());
    if !allocated.contains(&typed_rel) && ws.confine(&typed_rel).is_ok_and(|p| !p.exists()) {
        allocated.insert(typed_rel.clone());
        return Some(typed_rel);
    }
    None
}

fn synthesize_verified_route_prompt(
    asset_name: &str,
    description: &str,
    route_key: &str,
    candidates: &[ActiveCandidate],
) -> Option<String> {
    let trigger = sanitize_route_prompt(&derive_route_trigger(asset_name, description));
    let name_words = asset_name.replace('-', " ");

    let attempts = [
        trigger.clone(),
        format!("Run {name_words} when {trigger}"),
        format!("{name_words}: {trigger}"),
    ];

    for attempt in attempts {
        let clean = sanitize_route_prompt(&attempt);
        if clean.is_empty() {
            continue;
        }
        if route::lexical_pick(&clean, candidates).as_deref() == Some(route_key) {
            return Some(clean);
        }
    }
    None
}

fn sanitize_route_prompt(raw: &str) -> String {
    sanitize_single_line(raw)
        .replace("->", "to")
        .replace('→', "to")
}

fn update_simulated_description(
    sim_items: &mut [BudgetItem],
    sim_route_candidates: &mut [ActiveCandidate],
    asset_path: &str,
    route_key: &str,
    new_desc: &str,
) {
    for item in sim_items {
        if item.path == asset_path {
            item.description = new_desc.to_string();
        }
    }
    let new_tokens = text::token_set(new_desc);
    for cand in sim_route_candidates {
        if cand.path == route_key {
            cand.description = new_desc.to_string();
            cand.desc_tokens = new_tokens.clone();
        }
    }
}

fn format_rewrite_rationale(
    colliding: bool,
    missed_prompts: &[String],
    before_collisions: usize,
    after_collisions: usize,
    before_accuracy: Option<f64>,
    after_accuracy: Option<f64>,
) -> String {
    let mut parts = Vec::new();
    if colliding {
        parts.push(format!(
            "Reduced collisions from {before_collisions} to {after_collisions}"
        ));
    }
    if !missed_prompts.is_empty()
        && let (Some(b), Some(a)) = (before_accuracy, after_accuracy)
    {
        parts.push(format!(
            "Improved lexical routing accuracy from {:.1}% to {:.1}% ({} missed case(s))",
            b * 100.0,
            a * 100.0,
            missed_prompts.len()
        ));
    }
    if parts.is_empty() {
        "Sharpened routing trigger description.".to_string()
    } else {
        format!("{}.", parts.join("; "))
    }
}

// ---------------------------------------------------------------------------
// Apply, snapshot, history & rollback helpers
// ---------------------------------------------------------------------------

fn validate_proposal_target(
    proposal: &EvolutionProposal,
    target_rel: &str,
) -> Result<(), PeracError> {
    let parts: Vec<&str> = target_rel.split('/').collect();
    match proposal.kind {
        ProposalKind::RewriteDescription => {
            let valid = match parts.as_slice() {
                ["skills", name, "SKILL.md"] if Catalog::is_valid_name(name) => {
                    proposal.asset_path == format!("skills/{name}")
                }
                ["agents", file] => file
                    .strip_suffix(".md")
                    .filter(|stem| Catalog::is_valid_name(stem))
                    .is_some_and(|stem| {
                        proposal.asset_path == target_rel
                            || proposal.asset_path == format!("agents/{stem}")
                    }),
                _ => false,
            };
            if !valid {
                return Err(PeracError::Validation(format!(
                    "proposal {} RewriteDescription target \"{target_rel}\" must match skills/<name>/SKILL.md or agents/<name>.md for asset \"{}\"",
                    proposal.id, proposal.asset_path
                )));
            }
        }
        ProposalKind::CreateEvalTask => {
            let valid = matches!(
                parts.as_slice(),
                ["evals", "tasks", file]
                    if file.strip_suffix(".md").is_some_and(Catalog::is_valid_name)
            );
            if !valid {
                return Err(PeracError::Validation(format!(
                    "proposal {} CreateEvalTask target \"{target_rel}\" must be a top-level evals/tasks/<kebab-name>.md file",
                    proposal.id
                )));
            }
        }
        ProposalKind::AddRouteCases => {
            let valid_path = matches!(
                parts.as_slice(),
                ["evals", "routes", file]
                    if file.strip_suffix(".md").is_some_and(Catalog::is_valid_name)
            );
            if !valid_path {
                return Err(PeracError::Validation(format!(
                    "proposal {} AddRouteCases target \"{target_rel}\" must be a top-level evals/routes/<kebab-name>.md file",
                    proposal.id
                )));
            }
            validate_route_cases_content(&proposal.id, &proposal.after_text)?;
        }
    }
    Ok(())
}

fn validate_route_cases_content(proposal_id: &str, after_text: &str) -> Result<(), PeracError> {
    let normalized = after_text.replace("\r\n", "\n");
    let mut count = 0usize;
    for (idx, raw_line) in normalized.lines().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(body) = trimmed.strip_prefix("- ").map(str::trim) else {
            return Err(PeracError::Validation(format!(
                "proposal {proposal_id} route line {} must start with \"- <prompt> -> (skills|agents)/<name>\"",
                idx + 1
            )));
        };
        let Some((prompt_raw, target_raw)) = route::split_last_arrow(body) else {
            return Err(PeracError::Validation(format!(
                "proposal {proposal_id} route line {} is missing \"->\" or \"→\" target",
                idx + 1
            )));
        };
        if prompt_raw.trim().is_empty() {
            return Err(PeracError::Validation(format!(
                "proposal {proposal_id} route line {} has empty prompt",
                idx + 1
            )));
        }
        let target = target_raw.trim();
        if route::parse_route_target(target).is_none() {
            return Err(PeracError::Validation(format!(
                "proposal {proposal_id} route line {} has invalid target \"{target}\" — expected skills/<name> or agents/<name>",
                idx + 1
            )));
        }
        count += 1;
    }
    if count == 0 {
        return Err(PeracError::Validation(format!(
            "proposal {proposal_id} has no route cases"
        )));
    }
    Ok(())
}

fn load_staged_or_disk(
    ws: &Workspace,
    rel_path: &str,
    staged: &BTreeMap<String, String>,
    disk_cache: &mut BTreeMap<String, Option<String>>,
) -> Result<Option<String>, PeracError> {
    if !disk_cache.contains_key(rel_path) {
        let abs = ws.confine(rel_path)?;
        let prev = if abs.is_file() {
            Some(fs::read_to_string(&abs)?)
        } else {
            None
        };
        disk_cache.insert(rel_path.to_string(), prev);
    }

    if let Some(in_stage) = staged.get(rel_path) {
        return Ok(Some(in_stage.clone()));
    }
    Ok(disk_cache.get(rel_path).cloned().flatten())
}

fn replace_frontmatter_description(
    text: &str,
    new_description: &str,
    rel_path: &str,
) -> Result<String, PeracError> {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let normalized = text.replace("\r\n", "\n");
    let (bom, body) = match normalized.strip_prefix('\u{FEFF}') {
        Some(rest) => ("\u{FEFF}", rest),
        None => ("", normalized.as_str()),
    };

    let mut lines: Vec<&str> = body.split('\n').collect();
    if lines.first().copied() != Some("---") {
        return Err(PeracError::Validation(format!(
            "{rel_path}: missing leading --- frontmatter block"
        )));
    }
    let Some(close_idx) = lines
        .iter()
        .skip(1)
        .position(|l| *l == "---")
        .map(|i| i + 1)
    else {
        return Err(PeracError::Validation(format!(
            "{rel_path}: unclosed --- frontmatter block"
        )));
    };

    let replacement_line = format!("description: {new_description}");
    let mut owned_lines: Vec<String> = lines.drain(..).map(str::to_string).collect();
    let mut found_desc = false;

    for line in owned_lines[1..close_idx].iter_mut() {
        if let Some((key, _)) = line.split_once(':')
            && key.trim() == "description"
        {
            *line = replacement_line.clone();
            found_desc = true;
            break;
        }
    }

    if !found_desc {
        owned_lines.insert(close_idx, replacement_line);
    }

    let rebuilt = owned_lines.join(eol);
    Ok(format!("{bom}{rebuilt}"))
}

fn merge_route_cases(existing: Option<&str>, addition: &str) -> Option<String> {
    let new_lines: Vec<String> = addition
        .replace("\r\n", "\n")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    if new_lines.is_empty() {
        return None;
    }

    match existing {
        Some(raw) => {
            let mut normalized = raw.replace("\r\n", "\n");
            let existing_set: HashSet<String> =
                normalized.lines().map(|l| l.trim().to_string()).collect();

            let mut appended = false;
            if !normalized.is_empty() && !normalized.ends_with('\n') {
                normalized.push('\n');
            }
            for line in new_lines {
                if !existing_set.contains(&line) {
                    normalized.push_str(&line);
                    normalized.push('\n');
                    appended = true;
                }
            }
            appended.then_some(normalized)
        }
        None => {
            let mut out = String::from("# Evolved routing cases\n\n");
            for line in new_lines {
                out.push_str(&line);
                out.push('\n');
            }
            Some(out)
        }
    }
}

fn next_record_id(evo_dir: &std::path::Path, stamp: String) -> String {
    let mut seq = EVO_SEQ.fetch_add(1, Ordering::Relaxed);
    loop {
        let candidate = format!("evo-{stamp}-{seq:04}");
        if !evo_dir.join(format!("{candidate}.json")).exists() {
            return candidate;
        }
        seq += 1;
    }
}

fn validate_record_id(id: &str) -> Result<(), PeracError> {
    if id.is_empty()
        || id.starts_with('-')
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(PeracError::PathConfinement(id.to_string()));
    }
    Ok(())
}

fn write_record_atomic(
    ws: &Workspace,
    record_rel: &str,
    record: &EvolutionRecord,
) -> Result<(), PeracError> {
    let evo_dir = ws.confine(EVOLUTION_DIR)?;
    fs::create_dir_all(&evo_dir)?;

    let target_abs = ws.confine(record_rel)?;
    let file_name = target_abs
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| PeracError::PathConfinement(record_rel.to_string()))?;

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_rel = format!(
        "{EVOLUTION_DIR}/.{file_name}.{}.{seq}.tmp",
        std::process::id()
    );
    let tmp_abs = ws.confine(&tmp_rel)?;

    let mut json = serde_json::to_string_pretty(record)?;
    json.push('\n');

    fs::write(&tmp_abs, json)?;
    if let Err(err) = fs::rename(&tmp_abs, &target_abs) {
        let _ = fs::remove_file(&tmp_abs);
        return Err(PeracError::Io(err));
    }
    Ok(())
}

fn rollback_written_subset(ws: &Workspace, snapshots: &[FileSnapshot], written_paths: &[String]) {
    let written_set: HashSet<&str> = written_paths.iter().map(String::as_str).collect();
    for snap in snapshots {
        if !written_set.contains(snap.rel_path.as_str()) {
            continue;
        }
        let Ok(abs) = ws.confine(&snap.rel_path) else {
            continue;
        };
        if snap.existed {
            if let Some(ref prev) = snap.previous_content {
                let _ = fs::write(abs, prev);
            }
        } else {
            let _ = fs::remove_file(abs);
        }
    }
}

fn build_apply_summary(applied_proposals: &[String], touched_files: &[String]) -> String {
    format!(
        "Applied {} evolution proposal(s) across {} file(s).",
        applied_proposals.len(),
        touched_files.len()
    )
}

fn sanitize_single_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = s.chars().take(keep).collect();
    format!("{}...", prefix.trim_end())
}
