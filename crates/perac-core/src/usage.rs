use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use walkdir::WalkDir;

use crate::harness::HarnessKind;
use crate::hooks::TelemetryEvent;
use crate::link_state::is_link_or_junction;
use crate::prune::{collect_eval_result_assets, format_utc_date};
use crate::{AssetType, Catalog, IndexTable, PeracError, Status, Workspace};

const MS_PER_DAY: i64 = 86_400_000;

static SKILL_CALL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"Skill\(\s*([a-z0-9-]+)\s*\)").expect("skill call regex should compile")
});

/// Transcript source filter for usage scanning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UsageSource {
    #[default]
    All,
    Claude,
    Codex,
    Cursor,
    Gemini,
    OpenCode,
    Windsurf,
    Cline,
    Copilot,
}

impl UsageSource {
    /// Returns the canonical lowercase string identifier for this source.
    pub fn as_str(self) -> &'static str {
        match self {
            UsageSource::All => "all",
            UsageSource::Claude => "claude",
            UsageSource::Codex => "codex",
            UsageSource::Cursor => "cursor",
            UsageSource::Gemini => "gemini",
            UsageSource::OpenCode => "opencode",
            UsageSource::Windsurf => "windsurf",
            UsageSource::Cline => "cline",
            UsageSource::Copilot => "copilot",
        }
    }

    fn selected_harnesses(self) -> &'static [HarnessKind] {
        match self {
            UsageSource::All => &HarnessKind::ALL,
            UsageSource::Claude => &[HarnessKind::Claude],
            UsageSource::Codex => &[HarnessKind::Codex],
            UsageSource::Cursor => &[HarnessKind::Cursor],
            UsageSource::Gemini => &[HarnessKind::Gemini],
            UsageSource::OpenCode => &[HarnessKind::OpenCode],
            UsageSource::Windsurf => &[HarnessKind::Windsurf],
            UsageSource::Cline => &[HarnessKind::Cline],
            UsageSource::Copilot => &[HarnessKind::Copilot],
        }
    }
}

impl fmt::Display for UsageSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for UsageSource {
    type Err = PeracError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" => Ok(UsageSource::All),
            "claude" => Ok(UsageSource::Claude),
            "codex" => Ok(UsageSource::Codex),
            "cursor" => Ok(UsageSource::Cursor),
            "gemini" => Ok(UsageSource::Gemini),
            "opencode" => Ok(UsageSource::OpenCode),
            "windsurf" => Ok(UsageSource::Windsurf),
            "cline" => Ok(UsageSource::Cline),
            "copilot" => Ok(UsageSource::Copilot),
            other => Err(PeracError::Validation(format!(
                "unknown usage source \"{other}\" — expected all, claude, codex, cursor, gemini, opencode, windsurf, cline, copilot"
            ))),
        }
    }
}

/// Configuration for [`scan`].
#[derive(Debug, Clone, Default)]
pub struct UsageOptions {
    pub days: u64,
    pub source: UsageSource,
    pub roots: BTreeMap<HarnessKind, PathBuf>,
    pub now_ms: Option<i64>,
}

/// Aggregated transcript invocation counts for one catalogued skill or agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageRow {
    pub asset_type: AssetType,
    pub name: String,
    pub count: u64,
    pub first_ms: i64,
    pub last_ms: i64,
}

/// Summary of a transcript usage scan without exposing host transcript paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageScan {
    pub files: usize,
    pub lines: usize,
    pub rows: Vec<UsageRow>,
    pub unsupported_sources: Vec<String>,
    #[serde(default)]
    pub guardrail_events: usize,
}

/// Skill or agent with no recorded invocation within the configured window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnusedAsset {
    #[serde(rename = "type")]
    pub asset_type: AssetType,
    pub name: String,
    pub asset: String,
    pub status: Status,
    pub hits: u64,
    pub last: Option<String>,
    #[serde(rename = "hasResult")]
    pub has_result: bool,
    pub harnesses: String,
}

/// Recorded usage summary for an asset marked `deprecated` in `INDEX.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeprecatedUsage {
    pub asset: String,
    pub hits: u64,
    pub last: Option<String>,
}

/// Lists catalogued skills and agents with zero invocations (or last invocation older than `stale_days`).
pub fn unused_assets(
    ws: &Workspace,
    scan: &UsageScan,
    stale_days: u64,
    now_ms: Option<i64>,
) -> Vec<UnusedAsset> {
    let table = IndexTable::load(ws).ok();
    let eval_assets = collect_eval_result_assets(ws);

    let mut usage_by_asset: HashMap<(AssetType, &str), &UsageRow> =
        HashMap::with_capacity(scan.rows.len());
    for row in &scan.rows {
        usage_by_asset.insert((row.asset_type, row.name.as_str()), row);
    }

    let now = now_ms.unwrap_or_else(|| Utc::now().timestamp_millis());
    let stale_cutoff = (stale_days > 0).then(|| days_cutoff_ms(now, stale_days));
    let mut unused = Vec::new();

    for &asset_type in &[AssetType::Skill, AssetType::Agent] {
        for name in Catalog::names(ws, asset_type) {
            let row = usage_by_asset.get(&(asset_type, name.as_str())).copied();
            let is_unused = match row {
                None => true,
                Some(r) => stale_cutoff.is_some_and(|c| r.last_ms > 0 && r.last_ms < c),
            };
            if !is_unused {
                continue;
            }

            let asset_path = Catalog::path_of(asset_type, &name);
            let status = table
                .as_ref()
                .and_then(|t| t.status_for(&asset_path))
                .unwrap_or(Status::Active);
            let harnesses = table
                .as_ref()
                .and_then(|t| t.harnesses_for(&asset_path))
                .map(|list| list.join(", "))
                .unwrap_or_else(|| "any harness".to_string());
            let eval_key = format!("{}/{}", asset_type.dir_name(), name);
            let has_result = eval_assets.contains(&eval_key) || eval_assets.contains(&asset_path);

            unused.push(UnusedAsset {
                asset_type,
                name,
                asset: asset_path,
                status,
                hits: row.map_or(0, |r| r.count),
                last: row.and_then(|r| {
                    (r.last_ms > 0)
                        .then(|| format_utc_date(r.last_ms))
                        .flatten()
                }),
                has_result,
                harnesses,
            });
        }
    }

    unused
}

/// Lists assets marked `deprecated` in `INDEX.md` along with their recorded transcript usage.
pub fn deprecated_usage(ws: &Workspace, scan: &UsageScan) -> Vec<DeprecatedUsage> {
    let Ok(table) = IndexTable::load(ws) else {
        return Vec::new();
    };
    let mut usage_by_asset: HashMap<(AssetType, &str), &UsageRow> =
        HashMap::with_capacity(scan.rows.len());
    for row in &scan.rows {
        usage_by_asset.insert((row.asset_type, row.name.as_str()), row);
    }

    let mut deprecated = Vec::new();
    for &asset_type in &[AssetType::Skill, AssetType::Agent] {
        for name in Catalog::names(ws, asset_type) {
            let asset_path = Catalog::path_of(asset_type, &name);
            if table.status_for(&asset_path) != Some(Status::Deprecated) {
                continue;
            }
            let row = usage_by_asset.get(&(asset_type, name.as_str())).copied();
            deprecated.push(DeprecatedUsage {
                asset: asset_path,
                hits: row.map_or(0, |r| r.count),
                last: row.and_then(|r| {
                    (r.last_ms > 0)
                        .then(|| format_utc_date(r.last_ms))
                        .flatten()
                }),
            });
        }
    }
    deprecated
}

/// Streams harness JSONL transcripts to count recorded skill and agent invocations.
pub fn scan(ws: &Workspace, opts: &UsageOptions) -> UsageScan {
    let now_ms = opts.now_ms.unwrap_or_else(|| Utc::now().timestamp_millis());
    let cutoff_ms = (opts.days > 0).then(|| days_cutoff_ms(now_ms, opts.days));

    let (scan_roots, unsupported_sources) =
        resolve_transcript_root_entries(opts.source, &opts.roots);
    let known_skills: HashSet<String> = Catalog::names(ws, AssetType::Skill).into_iter().collect();
    let known_agents: HashSet<String> = Catalog::names(ws, AssetType::Agent).into_iter().collect();

    let mut files = 0usize;
    let mut lines = 0usize;
    let mut stats: HashMap<(AssetType, String), UsageRow> = HashMap::new();
    let mut native_files_by_harness: HashMap<HarnessKind, usize> = HashMap::new();
    let mut buf = Vec::with_capacity(4096);

    for (kind, root) in scan_roots {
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

            files += 1;

            if let Some(cutoff) = cutoff_ms
                && let Ok(meta) = entry.metadata()
                && let Ok(modified) = meta.modified()
                && let Some(mtime_ms) = system_time_ms(modified)
                && mtime_ms < cutoff
            {
                continue;
            }

            *native_files_by_harness.entry(kind).or_insert(0) += 1;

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
                lines += 1;

                if !has_candidate_needle(&buf) {
                    continue;
                }

                let parsed: Option<Value> = serde_json::from_slice(&buf).ok();
                let line_time_ms = parsed.as_ref().map_or(0, extract_timestamp_ms);

                if let Some(cutoff) = cutoff_ms
                    && line_time_ms > 0
                    && line_time_ms < cutoff
                {
                    continue;
                }

                if let Some(ref val) = parsed {
                    collect_structural_hits(
                        val,
                        &known_skills,
                        &known_agents,
                        line_time_ms,
                        &mut stats,
                    );
                }

                if contains_subslice(&buf, b"Skill(") {
                    let line_text = String::from_utf8_lossy(&buf);
                    for cap in SKILL_CALL_RE.captures_iter(&line_text) {
                        if let Some(name) = cap.get(1).map(|m| m.as_str())
                            && known_skills.contains(name)
                        {
                            bump(&mut stats, AssetType::Skill, name, line_time_ms);
                        }
                    }
                }
            }
        }
    }

    let telemetry = merge_telemetry_events(
        ws,
        opts.source,
        cutoff_ms,
        &native_files_by_harness,
        &known_skills,
        &known_agents,
        &mut stats,
    );
    if telemetry.matched_asset_events > 0 {
        files += 1;
        lines += telemetry.lines;
    }

    let mut rows: Vec<UsageRow> = stats.into_values().collect();
    rows.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.asset_type.cmp(&b.asset_type))
    });

    UsageScan {
        files,
        lines,
        rows,
        unsupported_sources,
        guardrail_events: telemetry.guardrail_events,
    }
}

pub(crate) fn days_cutoff_ms(now_ms: i64, days: u64) -> i64 {
    let delta = i64::try_from(days)
        .unwrap_or(i64::MAX)
        .saturating_mul(MS_PER_DAY);
    now_ms.saturating_sub(delta)
}

pub(crate) fn resolve_transcript_roots(
    source: UsageSource,
    custom_roots: &BTreeMap<HarnessKind, PathBuf>,
) -> (Vec<PathBuf>, Vec<String>) {
    let (entries, unsupported) = resolve_transcript_root_entries(source, custom_roots);
    let roots = entries.into_iter().map(|(_, path)| path).collect();
    (roots, unsupported)
}

fn resolve_transcript_root_entries(
    source: UsageSource,
    custom_roots: &BTreeMap<HarnessKind, PathBuf>,
) -> (Vec<(HarnessKind, PathBuf)>, Vec<String>) {
    let home = dirs::home_dir();
    let mut roots = Vec::new();
    let mut unsupported = Vec::new();

    for &kind in source.selected_harnesses() {
        if let Some(custom_root) = custom_roots.get(&kind) {
            roots.push((kind, custom_root.clone()));
            continue;
        }
        match kind {
            HarnessKind::Claude => {
                if let Some(ref h) = home {
                    roots.push((kind, h.join(".claude").join("projects")));
                }
            }
            HarnessKind::Codex => {
                if let Some(ref h) = home {
                    roots.push((kind, h.join(".codex").join("sessions")));
                }
            }
            HarnessKind::Cursor
            | HarnessKind::Gemini
            | HarnessKind::OpenCode
            | HarnessKind::Windsurf
            | HarnessKind::Cline
            | HarnessKind::Copilot => {
                unsupported.push(kind.as_str().to_string());
            }
        }
    }

    (roots, unsupported)
}

#[derive(Default)]
struct TelemetryMergeSummary {
    lines: usize,
    guardrail_events: usize,
    matched_asset_events: usize,
}

fn merge_telemetry_events(
    ws: &Workspace,
    source: UsageSource,
    cutoff_ms: Option<i64>,
    native_files_by_harness: &HashMap<HarnessKind, usize>,
    known_skills: &HashSet<String>,
    known_agents: &HashSet<String>,
    stats: &mut HashMap<(AssetType, String), UsageRow>,
) -> TelemetryMergeSummary {
    let Ok(path) = ws.confine(".perac-telemetry/events.jsonl") else {
        return TelemetryMergeSummary::default();
    };
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return TelemetryMergeSummary::default();
    };
    if is_link_or_junction(&path, &meta) || !meta.is_file() {
        return TelemetryMergeSummary::default();
    }
    let Ok(file) = File::open(&path) else {
        return TelemetryMergeSummary::default();
    };

    let mut summary = TelemetryMergeSummary::default();
    let mut reader = BufReader::new(file);
    let mut buf = Vec::with_capacity(1024);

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
        summary.lines += 1;

        let Ok(ev) = serde_json::from_slice::<TelemetryEvent>(&buf) else {
            continue;
        };

        let ts_ms = DateTime::parse_from_rfc3339(ev.ts.trim())
            .map(|dt| dt.timestamp_millis())
            .unwrap_or(0);
        if let Some(cutoff) = cutoff_ms
            && ts_ms > 0
            && ts_ms < cutoff
        {
            continue;
        }

        let harness_norm = ev.harness.trim().to_ascii_lowercase();
        if source != UsageSource::All && harness_norm != source.as_str() {
            continue;
        }

        match ev.event.as_str() {
            "pre-tool" => {
                if matches!(ev.decision.as_deref(), Some("block" | "warn")) {
                    summary.guardrail_events += 1;
                }
            }
            "post-tool" => {
                let Some(ref asset_path) = ev.asset else {
                    continue;
                };
                let native_covered = match harness_norm.as_str() {
                    "claude" => {
                        native_files_by_harness
                            .get(&HarnessKind::Claude)
                            .copied()
                            .unwrap_or(0)
                            > 0
                    }
                    "codex" => {
                        native_files_by_harness
                            .get(&HarnessKind::Codex)
                            .copied()
                            .unwrap_or(0)
                            > 0
                    }
                    _ => false,
                };
                if native_covered {
                    continue;
                }

                if let Some(skill_name) = asset_path.strip_prefix("skills/") {
                    if known_skills.contains(skill_name) {
                        bump(stats, AssetType::Skill, skill_name, ts_ms);
                        summary.matched_asset_events += 1;
                    }
                } else if let Some(agent_raw) = asset_path.strip_prefix("agents/") {
                    let agent_name = agent_raw.strip_suffix(".md").unwrap_or(agent_raw);
                    if known_agents.contains(agent_name) {
                        bump(stats, AssetType::Agent, agent_name, ts_ms);
                        summary.matched_asset_events += 1;
                    }
                }
            }
            _ => {}
        }
    }

    summary
}

pub(crate) fn system_time_ms(t: SystemTime) -> Option<i64> {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).ok(),
        Err(e) => i64::try_from(e.duration().as_millis()).ok().map(|v| -v),
    }
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn has_candidate_needle(line: &[u8]) -> bool {
    contains_subslice(line, b"\"skill\"")
        || contains_subslice(line, b"\\\"skill\\\"")
        || contains_subslice(line, b"subagent_type")
        || contains_subslice(line, b"Skill(")
}

pub(crate) fn extract_timestamp_ms(val: &Value) -> i64 {
    for key in ["timestamp", "created_at"] {
        if let Some(raw) = val.get(key).and_then(Value::as_str)
            && let Ok(dt) = DateTime::parse_from_rfc3339(raw.trim())
        {
            return dt.timestamp_millis();
        }
    }
    0
}

fn parse_arg_object(val: Option<&Value>) -> Option<Cow<'_, Map<String, Value>>> {
    match val {
        Some(Value::Object(map)) => Some(Cow::Borrowed(map)),
        Some(Value::String(raw)) => match serde_json::from_str::<Value>(raw) {
            Ok(Value::Object(map)) => Some(Cow::Owned(map)),
            _ => None,
        },
        _ => None,
    }
}

fn collect_structural_hits(
    node: &Value,
    known_skills: &HashSet<String>,
    known_agents: &HashSet<String>,
    line_time_ms: i64,
    stats: &mut HashMap<(AssetType, String), UsageRow>,
) {
    match node {
        Value::Array(items) => {
            for item in items {
                collect_structural_hits(item, known_skills, known_agents, line_time_ms, stats);
            }
        }
        Value::Object(map) => {
            if matches!(
                map.get("type").and_then(Value::as_str),
                Some("tool_use" | "function_call")
            ) && let Some(args) = parse_arg_object(map.get("input"))
                .or_else(|| parse_arg_object(map.get("arguments")))
            {
                if let Some(skill) = args.get("skill").and_then(Value::as_str)
                    && known_skills.contains(skill)
                {
                    bump(stats, AssetType::Skill, skill, line_time_ms);
                }
                if let Some(agent) = args.get("subagent_type").and_then(Value::as_str)
                    && known_agents.contains(agent)
                {
                    bump(stats, AssetType::Agent, agent, line_time_ms);
                }
            }
            for child in map.values() {
                collect_structural_hits(child, known_skills, known_agents, line_time_ms, stats);
            }
        }
        _ => {}
    }
}

fn bump(
    stats: &mut HashMap<(AssetType, String), UsageRow>,
    asset_type: AssetType,
    name: &str,
    line_time_ms: i64,
) {
    let key = (asset_type, name.to_string());
    let entry = stats.entry(key).or_insert_with(|| UsageRow {
        asset_type,
        name: name.to_string(),
        count: 0,
        first_ms: 0,
        last_ms: 0,
    });
    entry.count += 1;
    if line_time_ms > 0 {
        entry.first_ms = if entry.first_ms == 0 {
            line_time_ms
        } else {
            entry.first_ms.min(line_time_ms)
        };
        entry.last_ms = entry.last_ms.max(line_time_ms);
    }
}
