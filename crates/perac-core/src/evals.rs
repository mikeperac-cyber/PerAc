use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::provider::{GenerateRequest, LlmProvider};
use crate::route::strip_code_fences;
use crate::{AssetType, Catalog, PeracError, Workspace, parse_frontmatter};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Final recommendation recorded for an evaluated asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EvalVerdict {
    Keep,
    Narrow,
    Remove,
}

impl EvalVerdict {
    /// Returns the canonical lowercase verdict string.
    pub fn as_str(self) -> &'static str {
        match self {
            EvalVerdict::Keep => "keep",
            EvalVerdict::Narrow => "narrow",
            EvalVerdict::Remove => "remove",
        }
    }
}

impl fmt::Display for EvalVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EvalVerdict {
    type Err = PeracError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "keep" => Ok(EvalVerdict::Keep),
            "narrow" => Ok(EvalVerdict::Narrow),
            "remove" => Ok(EvalVerdict::Remove),
            other => Err(PeracError::Validation(format!(
                "unknown eval verdict \"{other}\" — expected keep, narrow, or remove"
            ))),
        }
    }
}

/// Parsed task specification from `evals/tasks/<name>.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalTask {
    pub name: String,
    pub file: String,
    pub asset: String,
    pub repeats: usize,
    pub prompt: String,
    pub criteria: String,
}

/// Collection of loaded eval tasks and validation diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalTaskSet {
    pub tasks: Vec<EvalTask>,
    pub problems: Vec<String>,
}

/// Per-criterion pass/fail comparison produced by the LLM judge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionGrade {
    pub criterion: String,
    pub baseline: String,
    pub with_asset: String,
    pub note: String,
}

/// Validated structured output returned by the LLM judge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgeVerdict {
    pub criteria: Vec<CriterionGrade>,
    pub verdict: EvalVerdict,
    pub summary: String,
}

/// Execution options for [`run_and_judge`].
#[derive(Debug, Clone)]
pub struct EvalRunOptions {
    pub model: String,
    pub judge_model: Option<String>,
    pub timeout_secs: u64,
    pub date_override: Option<String>,
}

/// Complete output and recorded markdown path from [`run_and_judge`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalRunResult {
    pub task: String,
    pub asset: String,
    pub model: String,
    pub judge_model: String,
    pub baseline_output: String,
    pub with_asset_output: String,
    pub judge: JudgeVerdict,
    pub result_file: String,
}

/// Summary metadata parsed from an eval result file under `evals/results/*.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalResultSummary {
    pub file: String,
    pub task: String,
    pub asset: String,
    pub recorded: String,
    pub model: String,
    pub harness: String,
    pub judge: Option<String>,
    pub verdict: Option<EvalVerdict>,
    pub human_override: bool,
}

/// Loads and validates all eval tasks under `evals/tasks/*.md`.
pub fn load_tasks(ws: &Workspace) -> EvalTaskSet {
    let mut tasks = Vec::new();
    let mut problems = Vec::new();

    let Ok(dir) = ws.confine("evals/tasks") else {
        return EvalTaskSet { tasks, problems };
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return EvalTaskSet { tasks, problems };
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
        let rel = format!("evals/tasks/{file_name}");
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

        let task_name = file_name
            .strip_suffix(".md")
            .unwrap_or(&file_name)
            .to_string();
        let fm = parse_frontmatter(&text);
        let asset = fm
            .as_ref()
            .and_then(|m| m.get("asset"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        let repeats = match fm.as_ref().and_then(|m| m.get("repeats")) {
            None => 1,
            Some(raw) => match raw.trim().parse::<usize>() {
                Ok(n) if n > 0 => n,
                _ => {
                    problems.push(format!(
                        "{rel}: invalid frontmatter repeats \"{raw}\" — expected positive integer"
                    ));
                    1
                }
            },
        };

        if asset.is_empty() {
            problems.push(format!(
                "{rel}: frontmatter needs \"asset: skills/<name>\" or \"agents/<name>\""
            ));
        } else if let Some((asset_type, name)) = parse_asset_ref(&asset) {
            if !Catalog::exists(ws, asset_type, name) {
                problems.push(format!("{rel}: unknown {} \"{name}\"", asset_type.as_str()));
            }
        } else {
            problems.push(format!(
                "{rel}: invalid asset \"{asset}\" — expected skills/<name> or agents/<name>"
            ));
        }

        let prompt = extract_markdown_section(&text, "Prompt");
        let criteria = extract_markdown_section(&text, "Pass criteria");
        if prompt.is_empty() {
            problems.push(format!("{rel}: missing or empty \"## Prompt\" section"));
        }
        if criteria.is_empty() {
            problems.push(format!(
                "{rel}: missing or empty \"## Pass criteria\" section"
            ));
        }

        tasks.push(EvalTask {
            name: task_name,
            file: rel,
            asset,
            repeats,
            prompt,
            criteria,
        });
    }

    EvalTaskSet { tasks, problems }
}

/// Lists and parses metadata summaries for recorded results under `evals/results/*.md`.
pub fn list_results(ws: &Workspace) -> Vec<EvalResultSummary> {
    let Ok(dir) = ws.confine("evals/results") else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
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

    let mut summaries = Vec::new();
    for file_name in file_names {
        let rel = format!("evals/results/{file_name}");
        let Ok(full) = ws.confine(&rel) else {
            continue;
        };
        if !full.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&full) else {
            continue;
        };

        let stem = file_name.strip_suffix(".md").unwrap_or(&file_name);
        let dated = split_dated_stem(stem);
        let fm = parse_frontmatter(&text);
        let fm_field = |key: &str| -> Option<String> {
            fm.as_ref()
                .and_then(|m| m.get(key))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };

        let task = fm_field("task").unwrap_or_else(|| {
            dated
                .map(|(t, _)| t.to_string())
                .unwrap_or_else(|| stem.to_string())
        });
        let recorded = fm_field("recorded")
            .unwrap_or_else(|| dated.map(|(_, d)| d.to_string()).unwrap_or_default());
        let asset = fm_field("asset").unwrap_or_default();
        let model = fm_field("model").unwrap_or_default();
        let harness = fm_field("harness").unwrap_or_default();
        let judge = fm_field("judge");
        let verdict = fm_field("verdict")
            .and_then(|v| v.parse::<EvalVerdict>().ok())
            .or_else(|| parse_verdict_section(&text));
        let human_override = fm_field("human_override")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            || !extract_markdown_section(&text, "Human override").is_empty();

        summaries.push(EvalResultSummary {
            file: rel,
            task,
            asset,
            recorded,
            model,
            harness,
            judge,
            verdict,
            human_override,
        });
    }

    summaries
}

/// Runs baseline and with-asset generations, grades both via LLM judge, and writes a result file atomically.
pub fn run_and_judge(
    ws: &Workspace,
    task_name: &str,
    provider: &dyn LlmProvider,
    opts: &EvalRunOptions,
) -> Result<EvalRunResult, PeracError> {
    if opts.model.trim().is_empty() {
        return Err(PeracError::Validation("model cannot be empty".to_string()));
    }
    if task_name.trim().is_empty() || task_name.contains('/') || task_name.contains('\\') {
        return Err(PeracError::Validation(format!(
            "invalid task name \"{task_name}\""
        )));
    }

    let task_set = load_tasks(ws);
    let task = task_set
        .tasks
        .iter()
        .find(|t| t.name == task_name)
        .cloned()
        .ok_or_else(|| {
            let available: Vec<&str> = task_set.tasks.iter().map(|t| t.name.as_str()).collect();
            if available.is_empty() {
                PeracError::Validation(format!("unknown eval task \"{task_name}\""))
            } else {
                PeracError::Validation(format!(
                    "unknown eval task \"{task_name}\" — available: {}",
                    available.join(", ")
                ))
            }
        })?;

    if task.prompt.is_empty() || task.criteria.is_empty() {
        return Err(PeracError::Validation(format!(
            "{}: task requires non-empty \"## Prompt\" and \"## Pass criteria\" sections",
            task.file
        )));
    }

    let (asset_type, asset_name) = parse_asset_ref(&task.asset).ok_or_else(|| {
        PeracError::Validation(format!(
            "{}: invalid asset \"{}\" — expected skills/<name> or agents/<name>",
            task.file, task.asset
        ))
    })?;
    if !Catalog::exists(ws, asset_type, asset_name) {
        return Err(PeracError::Validation(format!(
            "{}: unknown asset \"{}\"",
            task.file, task.asset
        )));
    }

    let asset_entry_rel = Catalog::entry_of(asset_type, asset_name);
    let asset_abs = ws.confine(&asset_entry_rel)?;
    let asset_text = fs::read_to_string(&asset_abs)?;

    let date = resolve_date(opts.date_override.as_deref())?;
    let result_rel = format!("evals/results/{}-{date}.md", task.name);
    // Validate confinement up front before invoking any model calls.
    let _result_abs_check = ws.confine(&result_rel)?;

    let baseline_output = provider.generate(&GenerateRequest {
        model: opts.model.clone(),
        system: None,
        prompt: task.prompt.clone(),
        json_mode: false,
        timeout_secs: opts.timeout_secs,
    })?;

    let with_asset_output = provider.generate(&GenerateRequest {
        model: opts.model.clone(),
        system: Some(asset_text),
        prompt: task.prompt.clone(),
        json_mode: false,
        timeout_secs: opts.timeout_secs,
    })?;

    let judge_model = opts
        .judge_model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&opts.model)
        .to_string();

    let judge_prompt = build_judge_prompt(&task, &baseline_output, &with_asset_output);
    let judge_raw = provider.generate(&GenerateRequest {
        model: judge_model.clone(),
        system: None,
        prompt: judge_prompt,
        json_mode: true,
        timeout_secs: opts.timeout_secs,
    })?;

    let judge = parse_judge_verdict(&judge_raw, &judge_model)?;
    let rendered = render_result_markdown(
        &task,
        &date,
        &opts.model,
        provider.name(),
        &judge_model,
        &baseline_output,
        &with_asset_output,
        &judge,
    );

    // Only touch `evals/results/` after judge JSON has been completely validated.
    atomic_write_in_results(ws, &result_rel, &rendered)?;

    Ok(EvalRunResult {
        task: task.name,
        asset: task.asset,
        model: opts.model.clone(),
        judge_model,
        baseline_output,
        with_asset_output,
        judge,
        result_file: result_rel,
    })
}

/// Applies a human verdict override in `evals/results/<file>.md`, preserving the original judge trail.
pub fn override_verdict(
    ws: &Workspace,
    result_rel_path: &str,
    verdict: EvalVerdict,
    note: Option<&str>,
) -> Result<PathBuf, PeracError> {
    let abs_path = ws.confine(result_rel_path)?;
    let normalized_rel = ws.rel(&abs_path);
    if !normalized_rel.starts_with("evals/results/") || !normalized_rel.ends_with(".md") {
        return Err(PeracError::Validation(format!(
            "override target \"{normalized_rel}\" must be a markdown file under evals/results/"
        )));
    }
    if !abs_path.is_file() {
        return Err(PeracError::Validation(format!(
            "result file \"{normalized_rel}\" does not exist"
        )));
    }

    let existing = fs::read_to_string(&abs_path)?;
    let updated = apply_human_override(&existing, verdict, note, &normalized_rel)?;
    atomic_write_in_results(ws, &normalized_rel, &updated)?;
    Ok(abs_path)
}

pub(crate) fn is_asset_waived(ws: &Workspace, asset_type: AssetType, name: &str) -> bool {
    let entry_rel = Catalog::entry_of(asset_type, name);
    ws.confine(&entry_rel)
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|text| parse_frontmatter(&text))
        .and_then(|fm| fm.get("evals").cloned())
        .is_some_and(|val| val.trim().eq_ignore_ascii_case("none"))
}

fn parse_asset_ref(asset: &str) -> Option<(AssetType, &str)> {
    let (prefix, name) = asset.split_once('/')?;
    if !Catalog::is_valid_name(name) {
        return None;
    }
    match prefix {
        "skills" => Some((AssetType::Skill, name)),
        "agents" => Some((AssetType::Agent, name)),
        _ => None,
    }
}

fn split_dated_stem(stem: &str) -> Option<(&str, &str)> {
    if stem.len() <= 11 {
        return None;
    }
    let split_idx = stem.len() - 11;
    let suffix = stem.get(split_idx..)?;
    let bytes = suffix.as_bytes();
    let is_dated = bytes[0] == b'-'
        && bytes[1..5].iter().all(u8::is_ascii_digit)
        && bytes[5] == b'-'
        && bytes[6..8].iter().all(u8::is_ascii_digit)
        && bytes[8] == b'-'
        && bytes[9..11].iter().all(u8::is_ascii_digit);
    if is_dated {
        Some((&stem[..split_idx], &stem[split_idx + 1..]))
    } else {
        None
    }
}

fn parse_verdict_section(text: &str) -> Option<EvalVerdict> {
    let section = extract_markdown_section(text, "Verdict");
    for line in section.lines() {
        let trimmed = line.trim();
        let candidate = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .unwrap_or(trimmed)
            .trim();
        if let Ok(verdict) = candidate.parse::<EvalVerdict>() {
            return Some(verdict);
        }
    }
    None
}

fn extract_markdown_section(text: &str, heading: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let target = format!("## {heading}");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let Some(start) = lines.iter().position(|line| line.trim() == target) else {
        return String::new();
    };

    let mut end = start + 1;
    let mut in_fence = false;
    while end < lines.len() {
        let trimmed = lines[end].trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
        } else if !in_fence && lines[end].starts_with("## ") {
            break;
        }
        end += 1;
    }

    lines[start + 1..end].join("\n").trim().to_string()
}

fn resolve_date(override_date: Option<&str>) -> Result<String, PeracError> {
    let Some(raw) = override_date else {
        return Ok(Utc::now().format("%Y-%m-%d").to_string());
    };
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        return Err(PeracError::Validation(format!(
            "invalid eval result date \"{raw}\""
        )));
    }
    Ok(trimmed.to_string())
}

fn build_judge_prompt(task: &EvalTask, baseline_output: &str, with_asset_output: &str) -> String {
    format!(
        "You are an impartial evaluator comparing two outputs for the same task.\n\
         Grade each pass criterion independently for Baseline (without asset) and With asset (with {} loaded).\n\
         Choose verdict:\n\
         - \"keep\": with_asset clearly improves pass rate or quality on the criteria\n\
         - \"narrow\": mixed/marginal improvement or only helps on part of the scope\n\
         - \"remove\": no improvement or worse than baseline\n\n\
         Respond with strict JSON only in this exact schema:\n\
         {{\"criteria\":[{{\"criterion\":\"...\",\"baseline\":\"pass|fail\",\"with_asset\":\"pass|fail\",\"note\":\"...\"}}],\"verdict\":\"keep|narrow|remove\",\"summary\":\"...\"}}\n\n\
         Task: {}\n\
         Asset: {}\n\n\
         Prompt:\n{}\n\n\
         Pass criteria:\n{}\n\n\
         Baseline output:\n{}\n\n\
         With-asset output:\n{}",
        task.asset,
        task.name,
        task.asset,
        task.prompt,
        task.criteria,
        baseline_output,
        with_asset_output
    )
}

#[derive(Deserialize)]
struct RawJudgeVerdict {
    criteria: Vec<RawCriterionGrade>,
    verdict: String,
    #[serde(default)]
    summary: Option<String>,
}

#[derive(Deserialize)]
struct RawCriterionGrade {
    criterion: String,
    baseline: String,
    with_asset: String,
    #[serde(default)]
    note: Option<String>,
}

fn parse_judge_verdict(raw: &str, judge_model: &str) -> Result<JudgeVerdict, PeracError> {
    let stripped = strip_code_fences(raw);
    let parsed: RawJudgeVerdict = serde_json::from_str(stripped).map_err(|err| {
        PeracError::Provider(format!(
            "invalid JSON from judge model \"{judge_model}\": {err}"
        ))
    })?;

    if parsed.criteria.is_empty() {
        return Err(PeracError::Provider(format!(
            "invalid judge JSON from \"{judge_model}\": criteria list must not be empty"
        )));
    }

    let verdict = parsed.verdict.parse::<EvalVerdict>().map_err(|err| {
        PeracError::Provider(format!("invalid judge JSON from \"{judge_model}\": {err}"))
    })?;

    let mut criteria = Vec::with_capacity(parsed.criteria.len());
    for item in parsed.criteria {
        let criterion = item.criterion.trim().to_string();
        if criterion.is_empty() {
            return Err(PeracError::Provider(format!(
                "invalid judge JSON from \"{judge_model}\": criterion text cannot be empty"
            )));
        }
        let baseline = normalize_grade(&item.baseline, "baseline", judge_model)?;
        let with_asset = normalize_grade(&item.with_asset, "with_asset", judge_model)?;
        criteria.push(CriterionGrade {
            criterion,
            baseline,
            with_asset,
            note: item.note.unwrap_or_default().trim().to_string(),
        });
    }

    Ok(JudgeVerdict {
        criteria,
        verdict,
        summary: parsed.summary.unwrap_or_default().trim().to_string(),
    })
}

fn normalize_grade(raw: &str, field: &str, judge_model: &str) -> Result<String, PeracError> {
    let normalized = raw.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "pass" | "fail" | "n/a" => Ok(normalized),
        other => Err(PeracError::Provider(format!(
            "invalid judge JSON from \"{judge_model}\": {field} grade \"{other}\" must be pass, fail, or n/a"
        ))),
    }
}

fn sanitize_frontmatter_value(value: &str) -> String {
    value
        .replace("\r\n", " ")
        .replace(['\n', '\r'], " ")
        .trim()
        .to_string()
}

#[allow(clippy::too_many_arguments)]
fn render_result_markdown(
    task: &EvalTask,
    date: &str,
    model: &str,
    provider_name: &str,
    judge_model: &str,
    baseline_output: &str,
    with_asset_output: &str,
    judge: &JudgeVerdict,
) -> String {
    let criteria_lines = judge
        .criteria
        .iter()
        .map(|grade| {
            if grade.note.is_empty() {
                format!(
                    "- {}: baseline {}, with asset {}",
                    grade.criterion, grade.baseline, grade.with_asset
                )
            } else {
                format!(
                    "- {}: baseline {}, with asset {} — {}",
                    grade.criterion, grade.baseline, grade.with_asset, grade.note
                )
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    let summary_block = if judge.summary.is_empty() {
        String::new()
    } else {
        format!("\n\nSummary: {}", judge.summary)
    };

    format!(
        "---\n\
         task: {}\n\
         asset: {}\n\
         recorded: {}\n\
         model: {}\n\
         harness: {}\n\
         judge: {}\n\
         verdict: {}\n\
         ---\n\n\
         # {}\n\n\
         ## Baseline\n\n\
         {}\n\n\
         ## With asset\n\n\
         {}\n\n\
         ## Judge breakdown\n\n\
         {}{}\n\n\
         ## Verdict\n\n\
         - {}\n",
        sanitize_frontmatter_value(&task.name),
        sanitize_frontmatter_value(&task.asset),
        sanitize_frontmatter_value(date),
        sanitize_frontmatter_value(model),
        sanitize_frontmatter_value(provider_name),
        sanitize_frontmatter_value(judge_model),
        judge.verdict.as_str(),
        task.name,
        baseline_output.trim(),
        with_asset_output.trim(),
        criteria_lines,
        summary_block,
        judge.verdict.as_str()
    )
}

fn apply_human_override(
    existing: &str,
    verdict: EvalVerdict,
    note: Option<&str>,
    rel_path: &str,
) -> Result<String, PeracError> {
    let normalized = existing.replace("\r\n", "\n");
    let stripped = normalized.strip_prefix('\u{FEFF}').unwrap_or(&normalized);
    let mut lines = stripped.split('\n');
    if lines.next() != Some("---") {
        return Err(PeracError::Validation(format!(
            "{rel_path}: missing leading --- frontmatter block"
        )));
    }

    let mut fm_lines = Vec::new();
    let mut closed = false;
    for line in lines.by_ref() {
        if line == "---" {
            closed = true;
            break;
        }
        fm_lines.push(line.to_string());
    }
    if !closed {
        return Err(PeracError::Validation(format!(
            "{rel_path}: unclosed --- frontmatter block"
        )));
    }

    let body_rest = lines.collect::<Vec<_>>().join("\n");
    let mut saw_verdict = false;
    let mut saw_override = false;
    let mut updated_fm = Vec::with_capacity(fm_lines.len() + 2);

    for line in fm_lines {
        if let Some((key, _)) = line.split_once(':') {
            match key.trim() {
                "verdict" => {
                    updated_fm.push(format!("verdict: {}", verdict.as_str()));
                    saw_verdict = true;
                    continue;
                }
                "human_override" => {
                    updated_fm.push("human_override: true".to_string());
                    saw_override = true;
                    continue;
                }
                _ => {}
            }
        }
        updated_fm.push(line);
    }

    if !saw_verdict {
        updated_fm.push(format!("verdict: {}", verdict.as_str()));
    }
    if !saw_override {
        updated_fm.push("human_override: true".to_string());
    }

    let body_trimmed = body_rest.trim_end_matches('\n');
    let note_line = note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|n| format!("\n- note: {}", sanitize_frontmatter_value(n)))
        .unwrap_or_default();

    let override_section = format!(
        "## Human override\n\n- verdict: {}{}\n",
        verdict.as_str(),
        note_line
    );

    if body_trimmed.is_empty() {
        Ok(format!(
            "---\n{}\n---\n\n{override_section}",
            updated_fm.join("\n")
        ))
    } else {
        Ok(format!(
            "---\n{}\n---\n{body_trimmed}\n\n{override_section}",
            updated_fm.join("\n")
        ))
    }
}

fn atomic_write_in_results(
    ws: &Workspace,
    result_rel: &str,
    content: &str,
) -> Result<(), PeracError> {
    let dir_abs = ws.confine("evals/results")?;
    fs::create_dir_all(&dir_abs)?;

    let target_abs = ws.confine(result_rel)?;
    if let Some(parent) = target_abs.parent() {
        fs::create_dir_all(parent)?;
    }
    let parent_rel = target_abs
        .parent()
        .map(|p| ws.rel(p))
        .filter(|rel| rel.starts_with("evals/results"))
        .ok_or_else(|| PeracError::PathConfinement(result_rel.to_string()))?;
    let file_name = target_abs
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| PeracError::PathConfinement(result_rel.to_string()))?;

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_rel = format!("{parent_rel}/.{file_name}.{}.{seq}.tmp", std::process::id());
    let tmp_abs = ws.confine(&tmp_rel)?;

    fs::write(&tmp_abs, content)?;
    if let Err(err) = fs::rename(&tmp_abs, &target_abs) {
        let _ = fs::remove_file(&tmp_abs);
        return Err(PeracError::Io(err));
    }
    Ok(())
}
