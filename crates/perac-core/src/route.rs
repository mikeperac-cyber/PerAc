use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::provider::{GenerateRequest, LlmProvider};
use crate::{AssetType, BudgetItem, Catalog, IndexTable, PeracError, Status, Workspace, text};

static NUMBERED_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(\d+)\s*[:.)-]\s*`?([a-z0-9/_-]+)`?")
        .expect("numbered route line regex should compile")
});

/// Single prompt-to-asset routing expectation loaded from `evals/routes/*.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteCase {
    pub file: String,
    pub prompt: String,
    pub expected: String,
}

/// Parsed routing suite along with any malformed or dangling target diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteSuite {
    pub cases: Vec<RouteCase>,
    pub problems: Vec<String>,
}

/// Outcome of routing a single [`RouteCase`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteCaseResult {
    pub prompt: String,
    pub expected: String,
    pub chosen: Option<String>,
    pub ok: bool,
}

/// Counted mismatch pair `<expected> -> <chosen>` across failed routing cases.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfusionPair {
    pub pair: String,
    pub count: usize,
}

/// Scored routing evaluation summary returned by [`run_lexical`] or [`run_model`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteReport {
    pub router: String,
    pub total: usize,
    pub right: usize,
    pub accuracy: f64,
    pub results: Vec<RouteCaseResult>,
    pub confusions: Vec<ConfusionPair>,
}

pub(crate) struct ActiveCandidate {
    pub(crate) path: String,
    pub(crate) description: String,
    pub(crate) name_tokens: BTreeSet<String>,
    pub(crate) desc_tokens: BTreeSet<String>,
}

/// Loads and validates all routing cases from `evals/routes/*.md`.
pub fn load_cases(ws: &Workspace) -> RouteSuite {
    let mut cases = Vec::new();
    let mut problems = Vec::new();

    let Ok(dir) = ws.confine("evals/routes") else {
        return RouteSuite { cases, problems };
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return RouteSuite { cases, problems };
    };

    let mut file_names = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with('_') || name_str.starts_with('.') || name_str == "README.md" {
            continue;
        }
        if name_str.ends_with(".md") {
            file_names.push(name_str.to_string());
        }
    }
    file_names.sort();

    for file_name in file_names {
        let rel = format!("evals/routes/{file_name}");
        let Ok(full) = ws.confine(&rel) else {
            continue;
        };
        if !full.is_file() {
            continue;
        }
        let text = match fs::read_to_string(&full) {
            Ok(text) => text,
            Err(err) => {
                problems.push(format!("{rel}: failed to read ({err})"));
                continue;
            }
        };

        for (idx, raw_line) in text.split('\n').enumerate() {
            let line = raw_line.trim_end_matches('\r');
            if !line.starts_with("- ") {
                continue;
            }
            let line_no = idx + 1;
            let body = line[2..].trim();
            let Some((prompt_raw, target_raw)) = split_last_arrow(body) else {
                problems.push(format!(
                    "{rel}:{line_no}: not a case — expected \"- <prompt> -> skills/<name>\" or \"agents/<name>\""
                ));
                continue;
            };

            let prompt = prompt_raw.trim();
            let target = target_raw.trim();
            if prompt.is_empty() {
                problems.push(format!("{rel}:{line_no}: empty routing prompt"));
                continue;
            }

            let Some((asset_type, name)) = parse_route_target(target) else {
                problems.push(format!(
                    "{rel}:{line_no}: invalid target \"{target}\" — expected skills/<name> or agents/<name>"
                ));
                continue;
            };

            if !Catalog::exists(ws, asset_type, name) {
                problems.push(format!(
                    "{rel}:{line_no}: \"{prompt}\" expects {target}, which does not exist"
                ));
            }

            cases.push(RouteCase {
                file: rel.clone(),
                prompt: prompt.to_string(),
                expected: target.to_string(),
            });
        }
    }

    RouteSuite { cases, problems }
}

/// Runs the offline lexical router against active (non-deprecated) skills and agents.
pub fn run_lexical(ws: &Workspace, suite: &RouteSuite) -> RouteReport {
    let candidates = active_route_candidates(ws);
    run_lexical_with_candidates(suite, &candidates)
}

pub(crate) fn run_lexical_with_candidates(
    suite: &RouteSuite,
    candidates: &[ActiveCandidate],
) -> RouteReport {
    score_lexical_candidates("lexical".to_string(), candidates, &suite.cases)
}

pub(crate) fn score_lexical_candidates(
    router: String,
    candidates: &[ActiveCandidate],
    cases: &[RouteCase],
) -> RouteReport {
    let chosen: Vec<Option<String>> = cases
        .iter()
        .map(|case| lexical_pick(&case.prompt, candidates))
        .collect();
    score_report(router, cases, chosen)
}

pub(crate) fn score_lexical_candidates_with_tokens(
    router: String,
    candidates: &[ActiveCandidate],
    cases: &[RouteCase],
    prompt_tokens: &[BTreeSet<String>],
) -> RouteReport {
    let chosen: Vec<Option<String>> = prompt_tokens
        .iter()
        .map(|tokens| lexical_pick_tokens(tokens, candidates))
        .collect();
    score_report(router, cases, chosen)
}

pub(crate) fn lexical_accuracy_with_tokens(
    cases: &[RouteCase],
    prompt_tokens: &[BTreeSet<String>],
    candidates: &[ActiveCandidate],
) -> f64 {
    if cases.is_empty() {
        return 0.0;
    }
    let right = cases
        .iter()
        .zip(prompt_tokens.iter())
        .filter(|(case, tokens)| {
            lexical_pick_tokens(tokens, candidates).as_deref() == Some(case.expected.as_str())
        })
        .count();
    right as f64 / cases.len() as f64
}

/// Routes every case in `suite` in a single structured call to `provider`.
pub fn run_model(
    ws: &Workspace,
    suite: &RouteSuite,
    provider: &dyn LlmProvider,
    model: &str,
    timeout_secs: u64,
) -> Result<RouteReport, PeracError> {
    if model.trim().is_empty() {
        return Err(PeracError::Validation("model cannot be empty".to_string()));
    }

    let router = format!("{}:{model}", provider.name());
    if suite.cases.is_empty() {
        return Ok(score_report(router, &suite.cases, Vec::new()));
    }

    let candidates = active_route_candidates(ws);
    let active_paths: BTreeSet<String> = candidates.iter().map(|c| c.path.clone()).collect();
    let prompt = build_model_prompt(&candidates, &suite.cases);

    let reply = provider.generate(&GenerateRequest {
        model: model.to_string(),
        system: None,
        prompt,
        json_mode: true,
        timeout_secs,
    })?;

    let chosen = parse_model_answers(&reply, suite.cases.len(), &active_paths);
    Ok(score_report(router, &suite.cases, chosen))
}

pub(crate) fn split_last_arrow(body: &str) -> Option<(&str, &str)> {
    let ascii_idx = body.rfind("->");
    let unicode_idx = body.rfind('→');
    match (ascii_idx, unicode_idx) {
        (Some(a), Some(u)) if a > u => Some((&body[..a], &body[a + 2..])),
        (Some(_), Some(u)) => Some((&body[..u], &body[u + '→'.len_utf8()..])),
        (Some(a), None) => Some((&body[..a], &body[a + 2..])),
        (None, Some(u)) => Some((&body[..u], &body[u + '→'.len_utf8()..])),
        (None, None) => None,
    }
}

pub(crate) fn parse_route_target(target: &str) -> Option<(AssetType, &str)> {
    let (prefix, name) = target.split_once('/')?;
    if !Catalog::is_valid_name(name) {
        return None;
    }
    match prefix {
        "skills" => Some((AssetType::Skill, name)),
        "agents" => Some((AssetType::Agent, name)),
        _ => None,
    }
}

pub(crate) fn candidates_from_budget_items(active_items: &[BudgetItem]) -> Vec<ActiveCandidate> {
    let mut candidates: Vec<ActiveCandidate> = active_items
        .iter()
        .filter(|item| {
            matches!(item.asset_type, AssetType::Skill | AssetType::Agent)
                && item.status != Status::Deprecated
        })
        .map(|item| {
            let normalized_path = format!("{}/{}", item.asset_type.dir_name(), item.name);
            let name_tokens = text::token_set(&item.name.replace('-', " "));
            let desc_tokens = text::token_set(&item.description);

            ActiveCandidate {
                path: normalized_path,
                description: item.description.clone(),
                name_tokens,
                desc_tokens,
            }
        })
        .collect();

    candidates.sort_by(|a, b| a.path.cmp(&b.path));
    candidates
}

pub(crate) fn active_route_candidates(ws: &Workspace) -> Vec<ActiveCandidate> {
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

        let normalized_path = format!("{}/{}", asset.asset_type.dir_name(), asset.name);
        let name_tokens = text::token_set(&asset.name.replace('-', " "));
        let desc_tokens = text::token_set(&asset.description);

        candidates.push(ActiveCandidate {
            path: normalized_path,
            description: asset.description,
            name_tokens,
            desc_tokens,
        });
    }

    candidates.sort_by(|a, b| a.path.cmp(&b.path));
    candidates
}

pub(crate) fn lexical_pick(prompt: &str, candidates: &[ActiveCandidate]) -> Option<String> {
    let prompt_tokens = text::token_set(prompt);
    lexical_pick_tokens(&prompt_tokens, candidates)
}

pub(crate) fn lexical_pick_tokens(
    prompt_tokens: &BTreeSet<String>,
    candidates: &[ActiveCandidate],
) -> Option<String> {
    if prompt_tokens.is_empty() {
        return None;
    }

    let mut best: Option<(&str, f64)> = None;
    for cand in candidates {
        let name_cov = text::coverage(prompt_tokens, &cand.name_tokens);
        let desc_cov = text::coverage(prompt_tokens, &cand.desc_tokens);
        let desc_jac = text::jaccard(prompt_tokens, &cand.desc_tokens);
        let score = name_cov * 2.0 + desc_cov + desc_jac * 0.5;
        if score <= 0.0 {
            continue;
        }

        let replace = match best {
            None => true,
            Some((best_path, best_score)) => {
                score > best_score || (score == best_score && cand.path.as_str() < best_path)
            }
        };
        if replace {
            best = Some((cand.path.as_str(), score));
        }
    }

    best.map(|(path, _)| path.to_string())
}

fn build_model_prompt(candidates: &[ActiveCandidate], cases: &[RouteCase]) -> String {
    let assets_block = candidates
        .iter()
        .enumerate()
        .map(|(idx, cand)| format!("{}. {}: {}", idx + 1, cand.path, cand.description))
        .collect::<Vec<_>>()
        .join("\n");

    let cases_block = cases
        .iter()
        .enumerate()
        .map(|(idx, case)| format!("{}. {}", idx + 1, case.prompt))
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        "You route user requests to workspace assets using only their descriptions.\n\
         For each numbered request, choose the single best matching asset path from the Assets list, or \"none\" if nothing fits.\n\
         Respond with strict JSON only in this exact shape: {{\"answers\": [\"skills/...\", ...]}} with exactly {} elements in request order.\n\n\
         Assets:\n{assets_block}\n\n\
         Requests:\n{cases_block}",
        cases.len()
    )
}

fn parse_model_answers(
    raw: &str,
    count: usize,
    active_paths: &BTreeSet<String>,
) -> Vec<Option<String>> {
    let stripped = strip_code_fences(raw);
    if let Ok(val) = serde_json::from_str::<Value>(stripped)
        && let Some(parsed) = extract_answers_from_json(&val, count, active_paths)
    {
        return parsed;
    }

    parse_numbered_lines(stripped, count, active_paths)
}

fn extract_answers_from_json(
    val: &Value,
    count: usize,
    active_paths: &BTreeSet<String>,
) -> Option<Vec<Option<String>>> {
    match val {
        Value::Array(items) => Some(map_json_array(items, count, active_paths)),
        Value::Object(map) => {
            if let Some(inner) = map.get("answers") {
                match inner {
                    Value::Array(items) => Some(map_json_array(items, count, active_paths)),
                    Value::Object(indexed) => {
                        Some(map_json_indexed_object(indexed, count, active_paths))
                    }
                    Value::String(text) => Some(parse_numbered_lines(text, count, active_paths)),
                    _ => None,
                }
            } else {
                let mapped = map_json_indexed_object(map, count, active_paths);
                if mapped.iter().any(Option::is_some) {
                    Some(mapped)
                } else {
                    None
                }
            }
        }
        _ => None,
    }
}

fn map_json_array(
    items: &[Value],
    count: usize,
    active_paths: &BTreeSet<String>,
) -> Vec<Option<String>> {
    (0..count)
        .map(|i| items.get(i).and_then(|v| normalize_choice(v, active_paths)))
        .collect()
}

fn map_json_indexed_object(
    map: &serde_json::Map<String, Value>,
    count: usize,
    active_paths: &BTreeSet<String>,
) -> Vec<Option<String>> {
    (1..=count)
        .map(|one_based| {
            map.get(&one_based.to_string())
                .and_then(|v| normalize_choice(v, active_paths))
        })
        .collect()
}

fn normalize_choice(val: &Value, active_paths: &BTreeSet<String>) -> Option<String> {
    let raw = match val {
        Value::String(s) => s.as_str(),
        Value::Object(map) => map
            .get("asset")
            .or_else(|| map.get("path"))
            .or_else(|| map.get("choice"))
            .and_then(Value::as_str)?,
        _ => return None,
    };
    validate_active_choice(raw, active_paths)
}

fn parse_numbered_lines(
    text: &str,
    count: usize,
    active_paths: &BTreeSet<String>,
) -> Vec<Option<String>> {
    let mut answers = vec![None; count];
    for line in text.split('\n') {
        let Some(caps) = NUMBERED_LINE_RE.captures(line.trim_end_matches('\r')) else {
            continue;
        };
        let Ok(one_based) = caps[1].parse::<usize>() else {
            continue;
        };
        if one_based == 0 || one_based > count {
            continue;
        }
        answers[one_based - 1] = validate_active_choice(&caps[2], active_paths);
    }
    answers
}

fn validate_active_choice(raw: &str, active_paths: &BTreeSet<String>) -> Option<String> {
    let cleaned = raw.trim().trim_matches('`').to_ascii_lowercase();
    if active_paths.contains(&cleaned) {
        Some(cleaned)
    } else {
        None
    }
}

pub(crate) fn strip_code_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.find('\n').map(|idx| &rest[idx + 1..]).unwrap_or(rest);
        after_lang
            .trim_end()
            .strip_suffix("```")
            .unwrap_or(after_lang)
            .trim()
    } else {
        trimmed
    }
}

fn score_report(router: String, cases: &[RouteCase], chosen: Vec<Option<String>>) -> RouteReport {
    let mut results = Vec::with_capacity(cases.len());
    let mut right = 0usize;
    let mut confusion_counts: BTreeMap<String, usize> = BTreeMap::new();

    for (idx, case) in cases.iter().enumerate() {
        let pick = chosen.get(idx).cloned().flatten();
        let ok = pick.as_deref() == Some(case.expected.as_str());
        if ok {
            right += 1;
        } else if let Some(ref wrong_choice) = pick {
            let pair = format!("{} -> {wrong_choice}", case.expected);
            *confusion_counts.entry(pair).or_insert(0) += 1;
        }
        results.push(RouteCaseResult {
            prompt: case.prompt.clone(),
            expected: case.expected.clone(),
            chosen: pick,
            ok,
        });
    }

    let total = results.len();
    let accuracy = if total == 0 {
        0.0
    } else {
        right as f64 / total as f64
    };

    let mut confusions: Vec<ConfusionPair> = confusion_counts
        .into_iter()
        .map(|(pair, count)| ConfusionPair { pair, count })
        .collect();
    confusions.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.pair.cmp(&b.pair)));

    RouteReport {
        router,
        total,
        right,
        accuracy,
        results,
        confusions,
    }
}
