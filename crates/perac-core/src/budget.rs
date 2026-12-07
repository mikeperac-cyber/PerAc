use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::sync::{LAZY_ROUTER_DESCRIPTION, LAZY_ROUTER_SKILL_NAME};
use crate::{Asset, AssetType, Catalog, IndexTable, PeracError, Profile, Status, Workspace, text};

/// Standing context budget record for a single skill or agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetItem {
    pub path: String,
    pub asset_type: AssetType,
    pub name: String,
    pub tokens: usize,
    pub status: Status,
    pub description: String,
}

/// Pair of assets whose descriptions overlap above the configured similarity threshold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Collision {
    pub a: String,
    pub b: String,
    pub similarity: f64,
}

/// Aggregated carried token cost for one profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileBudget {
    pub profile: String,
    pub assets: usize,
    pub tokens: usize,
}

/// Measures standing context token cost for every skill and agent in `assets`.
///
/// Results are sorted by `tokens` descending, then `path` ascending.
pub fn measure_with_assets(assets: &[Asset], table: Option<&IndexTable>) -> Vec<BudgetItem> {
    let mut items: Vec<BudgetItem> = assets
        .iter()
        .filter(|asset| matches!(asset.asset_type, AssetType::Skill | AssetType::Agent))
        .map(|asset| {
            let tokens = text::estimate_tokens(&format!("{}: {}", asset.name, asset.description));
            let status = table
                .and_then(|t| t.status_for(&asset.path))
                .unwrap_or(Status::Active);
            BudgetItem {
                path: asset.path.clone(),
                asset_type: asset.asset_type,
                name: asset.name.clone(),
                tokens,
                status,
                description: asset.description.clone(),
            }
        })
        .collect();

    items.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.path.cmp(&b.path)));
    items
}

/// Measures standing context token cost for every skill and agent in `ws`.
///
/// Results are sorted by `tokens` descending, then `path` ascending.
pub fn measure(ws: &Workspace) -> Vec<BudgetItem> {
    let table = IndexTable::load(ws).ok();
    let assets = Catalog::assets(ws);
    measure_with_assets(&assets, table.as_ref())
}

/// Filters `items` to those selected by `profile_name`, keyed strictly by `(AssetType, name)`.
pub fn for_profile(
    ws: &Workspace,
    items: &[BudgetItem],
    profile_name: &str,
) -> Result<Vec<BudgetItem>, PeracError> {
    let profile = Profile::load(ws, profile_name)?;
    let mut chosen: BTreeSet<(AssetType, String)> = BTreeSet::new();
    for asset_type in [AssetType::Skill, AssetType::Agent] {
        for name in profile.select(ws, asset_type) {
            chosen.insert((asset_type, name));
        }
    }

    Ok(items
        .iter()
        .filter(|item| chosen.contains(&(item.asset_type, item.name.clone())))
        .cloned()
        .collect())
}

/// Filters out deprecated assets that harnesses do not carry in standing context.
pub fn carried(items: &[BudgetItem]) -> Vec<BudgetItem> {
    items
        .iter()
        .filter(|item| item.status != Status::Deprecated)
        .cloned()
        .collect()
}

/// Sums the token cost of `items`.
pub fn total(items: &[BudgetItem]) -> usize {
    items.iter().map(|item| item.tokens).sum()
}

/// Estimates carried standing context tokens in Zero-Bloat Lazy Sync Mode:
/// the `perac-router` stub description (~41 tokens) plus directly synced active agents.
pub fn lazy_mode_tokens(active_items: &[BudgetItem]) -> usize {
    let router_tokens = text::estimate_tokens(&format!(
        "{LAZY_ROUTER_SKILL_NAME}: {LAZY_ROUTER_DESCRIPTION}"
    ));
    let agent_tokens: usize = active_items
        .iter()
        .filter(|item| item.asset_type == AssetType::Agent && item.status != Status::Deprecated)
        .map(|item| item.tokens)
        .sum();
    router_tokens + agent_tokens
}

/// Summarizes carried asset counts and token totals across every profile in `ws`.
pub fn by_profile(ws: &Workspace, items: &[BudgetItem]) -> Vec<ProfileBudget> {
    let mut summaries = Vec::new();
    for name in Profile::available(ws) {
        let Ok(selected) = for_profile(ws, items, &name) else {
            continue;
        };
        let active = carried(&selected);
        summaries.push(ProfileBudget {
            profile: name,
            assets: active.len(),
            tokens: total(&active),
        });
    }
    summaries.sort_by(|a, b| a.profile.cmp(&b.profile));
    summaries
}

/// Finds all pairs of items with description Jaccard similarity `>= threshold`.
///
/// Similarities are rounded to two decimal places and results are sorted by
/// `similarity` descending, then `a` and `b` ascending.
pub fn collisions(items: &[BudgetItem], threshold: f64) -> Vec<Collision> {
    let prepared: Vec<(&BudgetItem, BTreeSet<String>)> = items
        .iter()
        .map(|item| (item, text::token_set(&item.description)))
        .collect();

    let mut pairs = Vec::new();
    for i in 0..prepared.len() {
        for j in (i + 1)..prepared.len() {
            let raw_similarity = text::jaccard(&prepared[i].1, &prepared[j].1);
            if raw_similarity >= threshold {
                let similarity = (raw_similarity * 100.0).round() / 100.0;
                pairs.push(Collision {
                    a: prepared[i].0.path.clone(),
                    b: prepared[j].0.path.clone(),
                    similarity,
                });
            }
        }
    }

    pairs.sort_by(|x, y| {
        y.similarity
            .total_cmp(&x.similarity)
            .then_with(|| x.a.cmp(&y.a))
            .then_with(|| x.b.cmp(&y.b))
    });
    pairs
}
