use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::audit;
use crate::budget::{self, BudgetItem, Collision};
use crate::checks;
use crate::doctor::{self, DoctorOptions, DoctorReport};
use crate::guide::{self, GuideOptions, GuideReport};
use crate::hooks;
use crate::link_state::is_link_or_junction;
use crate::{PeracError, Workspace};

/// Workspace-relative JSONL path storing append-only health and routing trend snapshots.
pub const HISTORY_REL_PATH: &str = ".perac-history/snapshots.jsonl";

const HISTORY_DIR_REL: &str = ".perac-history";
const DEDUP_WINDOW_SECONDS: i64 = 21_600;
const COLLISION_THRESHOLD: f64 = 0.5;
const TELEMETRY_READ_LIMIT: usize = 10_000;

/// Point-in-time snapshot of workspace health, security, budget, routing, and guardrail metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistorySnapshot {
    pub ts: String,
    pub health_score: u8,
    pub grade: String,
    pub trust_score: u8,
    pub routing_accuracy: Option<f64>,
    pub active_assets: usize,
    pub total_tokens: usize,
    pub collisions: usize,
    pub blocked_guardrails: usize,
}

pub(crate) struct OverviewSnapshot {
    pub guide: GuideReport,
    pub doctor: DoctorReport,
    pub active_items: Vec<BudgetItem>,
    pub collisions: Vec<Collision>,
}

pub(crate) fn compute_overview_snapshot(
    ws: &Workspace,
    opts: &GuideOptions,
) -> Result<OverviewSnapshot, PeracError> {
    let check_report = checks::run(ws);
    let doctor = doctor::audit(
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
    let all_items = budget::measure(ws);
    let active_items = budget::carried(&all_items);
    let collisions = budget::collisions(&active_items, COLLISION_THRESHOLD);

    let guide = guide::diagnose_with_snapshot(
        ws,
        opts,
        &check_report,
        &doctor,
        &audit_report,
        &active_items,
        &collisions,
    );

    Ok(OverviewSnapshot {
        guide,
        doctor,
        active_items,
        collisions,
    })
}

/// Builds a [`HistorySnapshot`] from a precomputed [`GuideReport`] and collision count,
/// counting blocked `pre-tool` guardrail events from workspace telemetry.
pub fn build_snapshot_from_overview(
    ws: &Workspace,
    guide: &GuideReport,
    collisions_count: usize,
) -> HistorySnapshot {
    let blocked_guardrails = hooks::read_telemetry(ws, TELEMETRY_READ_LIMIT)
        .into_iter()
        .filter(|ev| ev.event == "pre-tool" && ev.decision.as_deref() == Some("block"))
        .count();

    HistorySnapshot {
        ts: Utc::now().to_rfc3339(),
        health_score: guide.health_score,
        grade: guide.grade.clone(),
        trust_score: guide.trust_score,
        routing_accuracy: guide.routing_accuracy,
        active_assets: guide.active_assets,
        total_tokens: guide.total_tokens,
        collisions: collisions_count,
        blocked_guardrails,
    }
}

/// Runs a single-pass workspace diagnostic snapshot and appends it to `.perac-history/snapshots.jsonl`
/// if metrics changed or at least 6 hours elapsed since the last recorded snapshot.
pub fn record_snapshot(
    ws: &Workspace,
    opts: &GuideOptions,
) -> Result<(HistorySnapshot, bool), PeracError> {
    let overview = compute_overview_snapshot(ws, opts)?;
    let snapshot = build_snapshot_from_overview(ws, &overview.guide, overview.collisions.len());
    let appended = append_if_changed(ws, &snapshot)?;
    Ok((snapshot, appended))
}

/// Appends `snapshot` to `.perac-history/snapshots.jsonl` unless the previous valid snapshot
/// has identical metrics (with `routing_accuracy` rounded to `1e-4`) within `< 6` hours.
pub fn append_if_changed(ws: &Workspace, snapshot: &HistorySnapshot) -> Result<bool, PeracError> {
    let dir = ws.confine(HISTORY_DIR_REL)?;
    let dir_exists = match fs::symlink_metadata(&dir) {
        Ok(meta) => {
            if is_link_or_junction(&dir, &meta) || !meta.is_dir() {
                return Err(PeracError::PathConfinement(HISTORY_DIR_REL.to_string()));
            }
            true
        }
        Err(err) if err.kind() == ErrorKind::NotFound => false,
        Err(err) => return Err(PeracError::Io(err)),
    };

    let path = ws.confine(HISTORY_REL_PATH)?;
    if dir_exists {
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if is_link_or_junction(&path, &meta) || !meta.is_file() {
                    return Err(PeracError::PathConfinement(HISTORY_REL_PATH.to_string()));
                }
                if let Some(last) = parse_history_file(&path, Some(1)).pop()
                    && is_duplicate_within_window(&last, snapshot)
                {
                    return Ok(false);
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(PeracError::Io(err)),
        }
    } else {
        fs::create_dir_all(&dir)?;
    }

    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    let line = serde_json::to_string(snapshot)?;
    writeln!(file, "{line}")?;
    file.flush()?;
    Ok(true)
}

/// Reads up to the last `limit` valid snapshots from `.perac-history/snapshots.jsonl`
/// in chronological order (oldest to newest), skipping malformed or empty lines.
pub fn list_history(ws: &Workspace, limit: usize) -> Vec<HistorySnapshot> {
    let Ok(dir) = ws.confine(HISTORY_DIR_REL) else {
        return Vec::new();
    };
    let Ok(dir_meta) = fs::symlink_metadata(&dir) else {
        return Vec::new();
    };
    if is_link_or_junction(&dir, &dir_meta) || !dir_meta.is_dir() {
        return Vec::new();
    }

    let Ok(path) = ws.confine(HISTORY_REL_PATH) else {
        return Vec::new();
    };
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return Vec::new();
    };
    if is_link_or_junction(&path, &meta) || !meta.is_file() {
        return Vec::new();
    }

    let bound = (limit > 0).then_some(limit);
    parse_history_file(&path, bound)
}

fn parse_history_file(path: &Path, limit: Option<usize>) -> Vec<HistorySnapshot> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let reader = BufReader::new(file);
    let mut ring = match limit {
        Some(cap) => VecDeque::with_capacity(cap.min(1024)),
        None => VecDeque::new(),
    };

    for line_res in reader.lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(snap) = serde_json::from_str::<HistorySnapshot>(trimmed) {
            if let Some(cap) = limit
                && ring.len() >= cap
            {
                ring.pop_front();
            }
            ring.push_back(snap);
        }
    }

    ring.into_iter().collect()
}

fn is_duplicate_within_window(last: &HistorySnapshot, cur: &HistorySnapshot) -> bool {
    if !same_metrics(last, cur) {
        return false;
    }
    let (Ok(last_ts), Ok(cur_ts)) = (
        DateTime::parse_from_rfc3339(&last.ts),
        DateTime::parse_from_rfc3339(&cur.ts),
    ) else {
        return false;
    };
    cur_ts.signed_duration_since(last_ts).num_seconds().abs() < DEDUP_WINDOW_SECONDS
}

fn same_metrics(a: &HistorySnapshot, b: &HistorySnapshot) -> bool {
    a.health_score == b.health_score
        && a.grade == b.grade
        && a.trust_score == b.trust_score
        && round_accuracy_1e4(a.routing_accuracy) == round_accuracy_1e4(b.routing_accuracy)
        && a.active_assets == b.active_assets
        && a.total_tokens == b.total_tokens
        && a.collisions == b.collisions
        && a.blocked_guardrails == b.blocked_guardrails
}

fn round_accuracy_1e4(acc: Option<f64>) -> Option<i64> {
    acc.filter(|v| v.is_finite())
        .map(|v| (v * 10_000.0).round() as i64)
}
