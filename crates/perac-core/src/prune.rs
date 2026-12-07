use std::collections::{HashMap, HashSet};
use std::fs;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::usage::{UsageRow, UsageScan, days_cutoff_ms};
use crate::{AssetType, Catalog, IndexTable, PeracError, Status, Workspace, parse_frontmatter};

/// Recommended lifecycle action for an asset based on transcript usage and eval evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PruneVerdict {
    Keep,
    Narrow,
    Deprecate,
}

impl PruneVerdict {
    fn sort_rank(self) -> u8 {
        match self {
            PruneVerdict::Deprecate => 0,
            PruneVerdict::Narrow => 1,
            PruneVerdict::Keep => 2,
        }
    }
}

/// Evaluation scorecard entry for one skill or agent in the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneCard {
    pub path: String,
    pub asset_type: AssetType,
    pub name: String,
    pub status: Status,
    pub hits: u64,
    pub last: Option<String>,
    pub has_eval_result: bool,
    pub verdict: PruneVerdict,
    pub reason: String,
}

/// Builds a read-only pruning scorecard across every catalogued skill and agent.
pub fn scorecard(
    ws: &Workspace,
    scan: &UsageScan,
    stale_days: u64,
    now_ms: Option<i64>,
) -> Vec<PruneCard> {
    let table = IndexTable::load(ws).ok();
    let eval_assets = collect_eval_result_assets(ws);

    let mut usage_by_asset: HashMap<(AssetType, &str), &UsageRow> =
        HashMap::with_capacity(scan.rows.len());
    for row in &scan.rows {
        usage_by_asset.insert((row.asset_type, row.name.as_str()), row);
    }

    let now = now_ms.unwrap_or_else(|| Utc::now().timestamp_millis());
    let stale_cutoff = (stale_days > 0).then(|| days_cutoff_ms(now, stale_days));

    let mut cards = Vec::new();
    for &asset_type in &[AssetType::Skill, AssetType::Agent] {
        for name in Catalog::names(ws, asset_type) {
            let path = Catalog::path_of(asset_type, &name);
            let status = table
                .as_ref()
                .and_then(|t| t.status_for(&path))
                .unwrap_or(Status::Active);

            let eval_key = format!("{}/{}", asset_type.dir_name(), name);
            let has_eval_result = eval_assets.contains(&eval_key) || eval_assets.contains(&path);

            let row = usage_by_asset.get(&(asset_type, name.as_str())).copied();
            let hits = row.map_or(0, |r| r.count);
            let last_ms = row.map_or(0, |r| r.last_ms);
            let last = if last_ms > 0 {
                format_utc_date(last_ms)
            } else {
                None
            };

            let (verdict, reason) = classify(status, hits, last_ms, stale_cutoff, has_eval_result);

            cards.push(PruneCard {
                path,
                asset_type,
                name,
                status,
                hits,
                last,
                has_eval_result,
                verdict,
                reason,
            });
        }
    }

    cards.sort_by(|a, b| {
        a.verdict
            .sort_rank()
            .cmp(&b.verdict.sort_rank())
            .then_with(|| a.path.cmp(&b.path))
    });
    cards
}

/// Applies `PruneVerdict::Deprecate` verdicts to `INDEX.md`, returning newly deprecated paths.
pub fn apply(ws: &Workspace, cards: &[PruneCard]) -> Result<Vec<String>, PeracError> {
    let mut table = IndexTable::load(ws)?;
    let mut deprecated = Vec::new();

    for card in cards {
        if card.verdict == PruneVerdict::Deprecate
            && card.status != Status::Deprecated
            && table.set_status(&card.path, Status::Deprecated)?
        {
            deprecated.push(card.path.clone());
        }
    }

    if !deprecated.is_empty() {
        table.save(ws)?;
    }

    Ok(deprecated)
}

/// Applies `PruneVerdict::Deprecate` verdicts to `INDEX.md`, refusing when `scan.files == 0`
/// so missing transcript logs never trigger mass deprecation.
pub fn apply_checked(
    ws: &Workspace,
    scan: &UsageScan,
    cards: &[PruneCard],
) -> Result<Vec<String>, PeracError> {
    if scan.files == 0 {
        return Err(PeracError::Validation(
            "no transcripts found — refusing to apply prune without transcript evidence"
                .to_string(),
        ));
    }
    apply(ws, cards)
}

fn classify(
    status: Status,
    hits: u64,
    last_ms: i64,
    stale_cutoff: Option<i64>,
    has_eval_result: bool,
) -> (PruneVerdict, String) {
    if status == Status::Deprecated {
        return (PruneVerdict::Keep, "already deprecated".to_string());
    }

    if hits > 0 {
        let is_stale = stale_cutoff.is_some_and(|cutoff| last_ms > 0 && last_ms < cutoff);
        if is_stale {
            if has_eval_result {
                return (
                    PruneVerdict::Narrow,
                    "stale in transcripts but has eval evidence — check description/routing"
                        .to_string(),
                );
            }
            return (
                PruneVerdict::Deprecate,
                "stale in transcripts and no eval evidence".to_string(),
            );
        }
        return (PruneVerdict::Keep, format!("used {hits} time(s)"));
    }

    if has_eval_result {
        (
            PruneVerdict::Narrow,
            "unused in transcripts but has eval evidence — check description/routing".to_string(),
        )
    } else {
        (
            PruneVerdict::Deprecate,
            "no recorded use and no eval evidence".to_string(),
        )
    }
}

pub(crate) fn format_utc_date(ms: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp_millis(ms).map(|dt| dt.format("%Y-%m-%d").to_string())
}

pub(crate) fn collect_eval_result_assets(ws: &Workspace) -> HashSet<String> {
    let mut assets = HashSet::new();
    let Ok(dir) = ws.confine("evals/results") else {
        return assets;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return assets;
    };

    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        if name_str.starts_with('_') || name_str.starts_with('.') || name_str == "README.md" {
            continue;
        }
        if !name_str.ends_with(".md") {
            continue;
        }
        let rel = format!("evals/results/{name_str}");
        let Ok(confined) = ws.confine(&rel) else {
            continue;
        };
        if !confined.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&confined) else {
            continue;
        };
        if let Some(fm) = parse_frontmatter(&text)
            && let Some(asset) = fm.get("asset").map(|s| s.trim()).filter(|s| !s.is_empty())
        {
            assets.insert(asset.to_string());
        }
    }

    assets
}
