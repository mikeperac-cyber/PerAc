use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs::File;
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
use crate::{AssetType, Catalog, PeracError, Workspace};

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
        }
    }

    fn selected_harnesses(self) -> &'static [HarnessKind] {
        match self {
            UsageSource::All => &HarnessKind::ALL,
            UsageSource::Claude => &[HarnessKind::Claude],
            UsageSource::Codex => &[HarnessKind::Codex],
            UsageSource::Cursor => &[HarnessKind::Cursor],
            UsageSource::Gemini => &[HarnessKind::Gemini],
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
            other => Err(PeracError::Validation(format!(
                "unknown usage source \"{other}\" — expected all, claude, codex, cursor, gemini"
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
}

/// Streams harness JSONL transcripts to count recorded skill and agent invocations.
pub fn scan(ws: &Workspace, opts: &UsageOptions) -> UsageScan {
    let now_ms = opts.now_ms.unwrap_or_else(|| Utc::now().timestamp_millis());
    let cutoff_ms = (opts.days > 0).then(|| days_cutoff_ms(now_ms, opts.days));

    let (scan_roots, unsupported_sources) = resolve_roots(opts);
    let known_skills: HashSet<String> = Catalog::names(ws, AssetType::Skill).into_iter().collect();
    let known_agents: HashSet<String> = Catalog::names(ws, AssetType::Agent).into_iter().collect();

    let mut files = 0usize;
    let mut lines = 0usize;
    let mut stats: HashMap<(AssetType, String), UsageRow> = HashMap::new();
    let mut buf = Vec::with_capacity(4096);

    for root in scan_roots {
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
    }
}

pub(crate) fn days_cutoff_ms(now_ms: i64, days: u64) -> i64 {
    let delta = i64::try_from(days)
        .unwrap_or(i64::MAX)
        .saturating_mul(MS_PER_DAY);
    now_ms.saturating_sub(delta)
}

fn resolve_roots(opts: &UsageOptions) -> (Vec<PathBuf>, Vec<String>) {
    let home = dirs::home_dir();
    let mut roots = Vec::new();
    let mut unsupported = Vec::new();

    for &kind in opts.source.selected_harnesses() {
        if let Some(custom_root) = opts.roots.get(&kind) {
            roots.push(custom_root.clone());
            continue;
        }
        match kind {
            HarnessKind::Claude => {
                if let Some(ref h) = home {
                    roots.push(h.join(".claude").join("projects"));
                }
            }
            HarnessKind::Codex => {
                if let Some(ref h) = home {
                    roots.push(h.join(".codex").join("sessions"));
                }
            }
            HarnessKind::Cursor | HarnessKind::Gemini => {
                unsupported.push(kind.as_str().to_string());
            }
        }
    }

    (roots, unsupported)
}

fn system_time_ms(t: SystemTime) -> Option<i64> {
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

fn extract_timestamp_ms(val: &Value) -> i64 {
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
