use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use walkdir::{DirEntry, WalkDir};

use crate::catalog::parse_mcp_manifest_value;
use crate::{
    AssetType, Catalog, HARNESS_NAMES, IndexRow, IndexTable, PeracError, Profile, Status,
    Workspace, parse_frontmatter,
};

const SCAN_SKIP_DIRS: &[&str] = &[
    "node_modules",
    "dist",
    "target",
    ".git",
    ".freebuff",
    ".superpowers",
    "references",
];

const SECRET_EXTS: &[&str] = &[
    "md", "json", "jsonc", "mjs", "js", "ts", "rs", "toml", "yml", "yaml", "sh", "ps1",
];

const MACHINE_PATH_EXTS: &[&str] = &[
    "md", "json", "jsonc", "mjs", "js", "ts", "rs", "toml", "yml", "yaml", "sh", "ps1", "txt",
];

static CROSS_REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(skills|agents|mcp|plugins)/([a-z0-9][a-z0-9-]*)")
        .expect("cross-reference regex should compile")
});

static SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(sk-[A-Za-z0-9]{20,}|ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY-----|xox[baprs]-[A-Za-z0-9-]{10,})",
    )
    .expect("secret regex should compile")
});

static WINDOWS_HOME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[A-Za-z]:\\Users\\[A-Za-z0-9._-]+")
        .expect("Windows home path regex should compile")
});

static UNIX_HOME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"/(?:Users|home)/[A-Za-z0-9._-]{2,}/").expect("Unix home path regex should compile")
});

/// Severity classification of a validation finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Problem,
    Warning,
    Note,
}

/// One structured validation finding produced by a specific rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub rule: String,
    pub severity: Severity,
    pub message: String,
}

/// Full workspace validation summary across all rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    pub ok: bool,
    pub assets: usize,
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
    pub details: Vec<Finding>,
}

struct Collector {
    problems: Vec<String>,
    warnings: Vec<String>,
    notes: Vec<String>,
    details: Vec<Finding>,
}

impl Collector {
    fn new() -> Self {
        Self {
            problems: Vec::new(),
            warnings: Vec::new(),
            notes: Vec::new(),
            details: Vec::new(),
        }
    }

    fn problem(&mut self, rule: &str, message: impl Into<String>) {
        let msg = message.into();
        self.problems.push(msg.clone());
        self.details.push(Finding {
            rule: rule.to_string(),
            severity: Severity::Problem,
            message: msg,
        });
    }

    fn warning(&mut self, rule: &str, message: impl Into<String>) {
        let msg = message.into();
        self.warnings.push(msg.clone());
        self.details.push(Finding {
            rule: rule.to_string(),
            severity: Severity::Warning,
            message: msg,
        });
    }

    fn note(&mut self, rule: &str, message: impl Into<String>) {
        let msg = message.into();
        self.notes.push(msg.clone());
        self.details.push(Finding {
            rule: rule.to_string(),
            severity: Severity::Note,
            message: msg,
        });
    }
}

/// Runs all workspace validation rules and returns a structured [`CheckReport`].
pub fn run(ws: &Workspace) -> CheckReport {
    let mut collector = Collector::new();
    let task_files = list_eval_markdown_files(ws, "evals/tasks");
    let result_files = list_eval_markdown_files(ws, "evals/results");

    let skill_names = Catalog::names(ws, AssetType::Skill);
    let agent_names = Catalog::names(ws, AssetType::Agent);
    let mcp_names = Catalog::names(ws, AssetType::Mcp);
    let plugin_names = Catalog::names(ws, AssetType::Plugin);
    let profile_names = Profile::available(ws);

    let assets = skill_names.len()
        + agent_names.len()
        + mcp_names.len()
        + plugin_names.len()
        + profile_names.len()
        + task_files.len();

    let mut existing_assets: HashSet<(AssetType, String)> = HashSet::with_capacity(
        skill_names.len() + agent_names.len() + mcp_names.len() + plugin_names.len(),
    );
    let mut known_paths: HashSet<String> = HashSet::with_capacity(
        skill_names.len() + agent_names.len() + mcp_names.len() + plugin_names.len(),
    );
    for (asset_type, names) in [
        (AssetType::Skill, &skill_names),
        (AssetType::Agent, &agent_names),
        (AssetType::Mcp, &mcp_names),
        (AssetType::Plugin, &plugin_names),
    ] {
        for name in names {
            known_paths.insert(Catalog::path_of(asset_type, name));
            if Catalog::exists(ws, asset_type, name) {
                existing_assets.insert((asset_type, name.clone()));
            }
        }
    }

    let table = load_index_table(ws, &mut collector);
    let index_rows: BTreeMap<&str, &IndexRow> =
        table.rows.iter().map(|r| (r.path.as_str(), r)).collect();

    let mut cached_contents: BTreeMap<String, String> = BTreeMap::new();
    let mut cached_frontmatter: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();

    check_skills(
        ws,
        &skill_names,
        &table,
        &index_rows,
        &mut cached_contents,
        &mut cached_frontmatter,
        &mut collector,
    );
    check_agents(
        ws,
        &agent_names,
        &table,
        &index_rows,
        &mut cached_contents,
        &mut cached_frontmatter,
        &mut collector,
    );
    check_mcp(ws, &mcp_names, &table, &index_rows, &mut collector);
    let parsed_plugins = check_plugins(ws, &plugin_names, &table, &index_rows, &mut collector);
    check_harnesses(&table, &parsed_plugins, &mut collector);
    check_index_targets(ws, &table, &known_paths, &mut collector);
    let loaded_profiles = check_profiles(ws, &profile_names, &existing_assets, &mut collector);
    let tasked_assets = check_eval_tasks(ws, &task_files, &existing_assets, &mut collector);
    let result_assets = check_eval_evidence(
        ws,
        &task_files,
        &result_files,
        &existing_assets,
        &mut collector,
    );
    check_cross_references(
        &skill_names,
        &agent_names,
        &cached_contents,
        &existing_assets,
        &mut collector,
    );
    check_statuses(&table, &loaded_profiles, &mut collector);
    check_eval_coverage(
        &skill_names,
        &agent_names,
        &cached_frontmatter,
        &tasked_assets,
        &result_assets,
        &mut collector,
    );
    check_workspace_hygiene(ws, &cached_contents, &mut collector);

    CheckReport {
        ok: collector.problems.is_empty(),
        assets,
        problems: collector.problems,
        warnings: collector.warnings,
        notes: collector.notes,
        details: collector.details,
    }
}

fn asset_exists_fast(
    ws: &Workspace,
    existing_assets: &HashSet<(AssetType, String)>,
    asset_type: AssetType,
    name: &str,
) -> bool {
    if existing_assets.contains(&(asset_type, name.to_string())) {
        return true;
    }
    if name.is_empty() || name.contains('/') || name.contains('\\') {
        return false;
    }
    if name.starts_with('_') || name.starts_with('.') || name == "README" || name == "README.md" {
        return Catalog::exists(ws, asset_type, name);
    }
    false
}

fn normalize_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn load_index_table(ws: &Workspace, collector: &mut Collector) -> IndexTable {
    match ws.confine("INDEX.md") {
        Ok(path) if path.is_file() => match fs::read_to_string(&path) {
            Ok(content) => IndexTable::parse(&content),
            Err(err) => {
                collector.problem("index", format!("INDEX.md: failed to read ({err})"));
                IndexTable::parse("")
            }
        },
        Ok(_) => {
            collector.problem("index", "INDEX.md is missing");
            IndexTable::parse("")
        }
        Err(err) => {
            collector.problem("index", format!("INDEX.md: {err}"));
            IndexTable::parse("")
        }
    }
}

fn check_index_targets(
    ws: &Workspace,
    table: &IndexTable,
    known_paths: &HashSet<String>,
    collector: &mut Collector,
) {
    for row in &table.rows {
        let is_asset_row = row.path.starts_with("skills/")
            || row.path.starts_with("agents/")
            || row.path.starts_with("mcp/")
            || row.path.starts_with("plugins/");
        if !is_asset_row {
            continue;
        }
        if known_paths.contains(&row.path) {
            continue;
        }
        match ws.confine(&row.path) {
            Ok(target) if target.exists() => {}
            Ok(_) => collector.problem(
                "index",
                format!("INDEX.md row for {}: asset does not exist", row.path),
            ),
            Err(_) => collector.problem(
                "index",
                format!("INDEX.md row for {}: invalid or escaping path", row.path),
            ),
        }
    }
}

fn check_routing_description(
    rule: &str,
    asset_path: &str,
    description: Option<&str>,
    index_rows: &BTreeMap<&str, &IndexRow>,
    warn_long: bool,
    collector: &mut Collector,
) {
    let Some(desc) = description.map(str::trim).filter(|s| !s.is_empty()) else {
        collector.problem(rule, format!("{asset_path}: description is required"));
        return;
    };

    let prefix: String = desc.chars().take(8).collect();
    if !prefix.eq_ignore_ascii_case("use when") {
        collector.problem(
            rule,
            format!(
                "{asset_path}: description must start with \"Use when\" — it is the routing signal"
            ),
        );
    }

    if let Some(row) = index_rows.get(asset_path)
        && normalize_ws(&row.description) != normalize_ws(desc)
    {
        collector.problem(
            rule,
            format!(
                "{asset_path}: INDEX.md description differs from frontmatter — rewrite the row to match"
            ),
        );
    }

    if warn_long {
        let char_count = desc.chars().count();
        if char_count > 1024 {
            collector.warning(
                rule,
                format!("{asset_path}: description is {char_count} chars (aim under 1024)"),
            );
        }
    }
}

fn check_manifest_description(
    rule: &str,
    asset_path: &str,
    description: Option<&str>,
    source_label: &str,
    index_rows: &BTreeMap<&str, &IndexRow>,
    collector: &mut Collector,
) {
    let Some(desc) = description.map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    if let Some(row) = index_rows.get(asset_path)
        && normalize_ws(&row.description) != normalize_ws(desc)
    {
        collector.problem(
            rule,
            format!(
                "{asset_path}: INDEX.md description differs from {source_label} — rewrite the row to match"
            ),
        );
    }
}

fn check_skills(
    ws: &Workspace,
    skill_names: &[String],
    table: &IndexTable,
    index_rows: &BTreeMap<&str, &IndexRow>,
    cached_contents: &mut BTreeMap<String, String>,
    cached_frontmatter: &mut BTreeMap<String, BTreeMap<String, String>>,
    collector: &mut Collector,
) {
    for name in skill_names {
        let asset_path = Catalog::path_of(AssetType::Skill, name);
        if !table.has_path(&asset_path) {
            collector.problem("skills", format!("{asset_path}: missing from INDEX.md"));
        }
        if !Catalog::is_valid_name(name) {
            collector.problem(
                "skills",
                format!(
                    "{asset_path}: invalid skill name \"{name}\" — expected ^[a-z0-9][a-z0-9-]*$"
                ),
            );
        }

        let skill_rel = Catalog::entry_of(AssetType::Skill, name);
        let Ok(skill_file) = ws.confine(&skill_rel) else {
            collector.problem("skills", format!("{asset_path}: missing SKILL.md"));
            continue;
        };
        if !skill_file.is_file() {
            collector.problem("skills", format!("{asset_path}: missing SKILL.md"));
            continue;
        }
        let text = match fs::read_to_string(&skill_file) {
            Ok(text) => text,
            Err(err) => {
                collector.problem("skills", format!("{skill_rel}: failed to read ({err})"));
                continue;
            }
        };
        let fm = parse_frontmatter(&text);
        cached_contents.insert(skill_rel.clone(), text);
        let Some(fm) = fm else {
            collector.problem(
                "skills",
                format!("{skill_rel}: missing --- frontmatter block"),
            );
            continue;
        };
        let fm_name = fm.get("name").map(String::as_str).unwrap_or("");
        if fm_name != name {
            collector.problem(
                "skills",
                format!("{skill_rel}: name \"{fm_name}\" must equal folder \"{name}\""),
            );
        }
        check_routing_description(
            "skills",
            &asset_path,
            fm.get("description").map(String::as_str),
            index_rows,
            true,
            collector,
        );
        cached_frontmatter.insert(skill_rel, fm);
    }
}

fn check_agents(
    ws: &Workspace,
    agent_names: &[String],
    table: &IndexTable,
    index_rows: &BTreeMap<&str, &IndexRow>,
    cached_contents: &mut BTreeMap<String, String>,
    cached_frontmatter: &mut BTreeMap<String, BTreeMap<String, String>>,
    collector: &mut Collector,
) {
    for name in agent_names {
        let asset_path = Catalog::path_of(AssetType::Agent, name);
        if !table.has_path(&asset_path) {
            collector.problem("agents", format!("{asset_path}: missing from INDEX.md"));
        }
        if !Catalog::is_valid_name(name) {
            collector.problem(
                "agents",
                format!(
                    "{asset_path}: invalid agent name \"{name}\" — expected ^[a-z0-9][a-z0-9-]*$"
                ),
            );
        }

        let Ok(agent_file) = ws.confine(&asset_path) else {
            collector.problem("agents", format!("{asset_path}: missing file"));
            continue;
        };
        let text = match fs::read_to_string(&agent_file) {
            Ok(text) => text,
            Err(err) => {
                collector.problem("agents", format!("{asset_path}: failed to read ({err})"));
                continue;
            }
        };
        let fm = parse_frontmatter(&text);
        cached_contents.insert(asset_path.clone(), text);
        let Some(fm) = fm else {
            collector.problem(
                "agents",
                format!("{asset_path}: missing --- frontmatter block"),
            );
            continue;
        };
        let fm_name = fm.get("name").map(String::as_str).unwrap_or("");
        if fm_name != name {
            collector.problem(
                "agents",
                format!("{asset_path}: name \"{fm_name}\" must equal filename \"{name}\""),
            );
        }
        check_routing_description(
            "agents",
            &asset_path,
            fm.get("description").map(String::as_str),
            index_rows,
            false,
            collector,
        );
        cached_frontmatter.insert(asset_path, fm);
    }
}

fn check_mcp(
    ws: &Workspace,
    mcp_names: &[String],
    table: &IndexTable,
    index_rows: &BTreeMap<&str, &IndexRow>,
    collector: &mut Collector,
) {
    for name in mcp_names {
        let asset_path = Catalog::path_of(AssetType::Mcp, name);
        if !table.has_path(&asset_path) {
            collector.problem("mcp", format!("{asset_path}: missing from INDEX.md"));
        }

        let mcp_json_rel = format!("{asset_path}/mcp.json");
        let pkg_rel = format!("{asset_path}/package.json");
        let cargo_rel = format!("{asset_path}/Cargo.toml");
        let mcp_json_file = ws.confine(&mcp_json_rel).ok().filter(|p| p.is_file());
        let pkg_file = ws.confine(&pkg_rel).ok().filter(|p| p.is_file());
        let cargo_file = ws.confine(&cargo_rel).ok().filter(|p| p.is_file());

        if mcp_json_file.is_none() && pkg_file.is_none() && cargo_file.is_none() {
            collector.problem(
                "mcp",
                format!("{asset_path}: missing mcp.json, package.json, or Cargo.toml"),
            );
        }

        if let Some(mcp_json_path) = mcp_json_file {
            validate_mcp_manifest_json(
                name,
                &asset_path,
                &mcp_json_rel,
                &mcp_json_path,
                index_rows,
                collector,
            );
        }

        if let Some(pkg_path) = pkg_file {
            validate_mcp_package_json(&asset_path, &pkg_rel, &pkg_path, index_rows, collector);
        }
        if let Some(cargo_path) = cargo_file {
            validate_mcp_cargo_toml(&asset_path, &cargo_rel, &cargo_path, index_rows, collector);
        }

        let has_readme = ws
            .confine(&format!("{asset_path}/README.md"))
            .is_ok_and(|p| p.is_file());
        if !has_readme {
            collector.warning(
                "mcp",
                format!("{asset_path}: missing README.md (document its tools)"),
            );
        }
    }
}

fn validate_mcp_manifest_json(
    name: &str,
    asset_path: &str,
    mcp_json_rel: &str,
    mcp_json_path: &Path,
    index_rows: &BTreeMap<&str, &IndexRow>,
    collector: &mut Collector,
) {
    let text = match fs::read_to_string(mcp_json_path) {
        Ok(text) => text,
        Err(err) => {
            collector.problem("mcp", format!("{mcp_json_rel}: failed to read ({err})"));
            return;
        }
    };
    let manifest: serde_json::Value = match serde_json::from_str(&text) {
        Ok(val) => val,
        Err(err) => {
            collector.problem("mcp", format!("{mcp_json_rel}: invalid JSON ({err})"));
            return;
        }
    };
    if let Err(problems) = parse_mcp_manifest_value(name, mcp_json_rel, &manifest) {
        for msg in problems {
            collector.problem("mcp", msg);
        }
    }
    check_manifest_description(
        "mcp",
        asset_path,
        manifest.get("description").and_then(|v| v.as_str()),
        "mcp.json",
        index_rows,
        collector,
    );
}

fn validate_mcp_package_json(
    asset_path: &str,
    pkg_rel: &str,
    pkg_path: &Path,
    index_rows: &BTreeMap<&str, &IndexRow>,
    collector: &mut Collector,
) {
    let text = match fs::read_to_string(pkg_path) {
        Ok(text) => text,
        Err(err) => {
            collector.problem("mcp", format!("{pkg_rel}: failed to read ({err})"));
            return;
        }
    };
    let pkg: serde_json::Value = match serde_json::from_str(&text) {
        Ok(val) => val,
        Err(err) => {
            collector.problem("mcp", format!("{pkg_rel}: invalid JSON ({err})"));
            return;
        }
    };
    if !pkg.is_object() {
        collector.problem("mcp", format!("{pkg_rel}: expected JSON object"));
        return;
    }

    let has_name = pkg
        .get("name")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    if !has_name {
        collector.problem("mcp", format!("{pkg_rel}: name is required"));
    }

    let has_version = pkg
        .get("version")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    if !has_version {
        collector.problem("mcp", format!("{pkg_rel}: version is required"));
    }

    let has_build = pkg
        .get("scripts")
        .and_then(|s| s.get("build"))
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    if !has_build {
        collector.warning("mcp", format!("{pkg_rel}: no build script"));
    }

    check_manifest_description(
        "mcp",
        asset_path,
        pkg.get("description").and_then(|v| v.as_str()),
        "package.json",
        index_rows,
        collector,
    );
}

fn validate_mcp_cargo_toml(
    asset_path: &str,
    cargo_rel: &str,
    cargo_path: &Path,
    index_rows: &BTreeMap<&str, &IndexRow>,
    collector: &mut Collector,
) {
    let text = match fs::read_to_string(cargo_path) {
        Ok(text) => text,
        Err(err) => {
            collector.problem("mcp", format!("{cargo_rel}: failed to read ({err})"));
            return;
        }
    };
    let manifest: toml::Value = match toml::from_str(&text) {
        Ok(val) => val,
        Err(err) => {
            collector.problem("mcp", format!("{cargo_rel}: invalid TOML ({err})"));
            return;
        }
    };
    let Some(pkg) = manifest.get("package").and_then(|v| v.as_table()) else {
        collector.problem("mcp", format!("{cargo_rel}: [package] table is required"));
        return;
    };

    let has_name = pkg
        .get("name")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    if !has_name {
        collector.problem("mcp", format!("{cargo_rel}: [package].name is required"));
    }

    let has_version = pkg.get("version").is_some_and(|v| {
        v.as_str().is_some_and(|s| !s.trim().is_empty())
            || v.as_table()
                .and_then(|t| t.get("workspace"))
                .and_then(|w| w.as_bool())
                == Some(true)
    });
    if !has_version {
        collector.problem("mcp", format!("{cargo_rel}: [package].version is required"));
    }

    check_manifest_description(
        "mcp",
        asset_path,
        pkg.get("description").and_then(|v| v.as_str()),
        "Cargo.toml",
        index_rows,
        collector,
    );
}

fn check_plugins(
    ws: &Workspace,
    plugin_names: &[String],
    table: &IndexTable,
    index_rows: &BTreeMap<&str, &IndexRow>,
    collector: &mut Collector,
) -> Vec<(String, serde_json::Value)> {
    let mut parsed_plugins = Vec::new();
    for name in plugin_names {
        let asset_path = Catalog::path_of(AssetType::Plugin, name);
        if !table.has_path(&asset_path) {
            collector.problem("plugins", format!("{asset_path}: missing from INDEX.md"));
        }

        let manifest_rel = Catalog::entry_of(AssetType::Plugin, name);
        let Ok(manifest_path) = ws.confine(&manifest_rel) else {
            collector.problem("plugins", format!("{asset_path}: missing plugin.json"));
            continue;
        };
        if !manifest_path.is_file() {
            collector.problem("plugins", format!("{asset_path}: missing plugin.json"));
            continue;
        }

        let text = match fs::read_to_string(&manifest_path) {
            Ok(text) => text,
            Err(err) => {
                collector.problem("plugins", format!("{manifest_rel}: failed to read ({err})"));
                continue;
            }
        };
        let plugin: serde_json::Value = match serde_json::from_str(&text) {
            Ok(val) => val,
            Err(err) => {
                collector.problem("plugins", format!("{manifest_rel}: invalid JSON ({err})"));
                continue;
            }
        };
        if !plugin.is_object() {
            collector.problem("plugins", format!("{manifest_rel}: expected JSON object"));
            continue;
        }

        let p_name = plugin.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if p_name != name {
            collector.problem(
                "plugins",
                format!("{manifest_rel}: name \"{p_name}\" must equal folder \"{name}\""),
            );
        }

        let has_version = plugin
            .get("version")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());
        if !has_version {
            collector.problem("plugins", format!("{manifest_rel}: version is required"));
        }

        check_manifest_description(
            "plugins",
            &asset_path,
            plugin.get("description").and_then(|v| v.as_str()),
            "plugin.json",
            index_rows,
            collector,
        );

        for key in ["skills", "agents", "mcp"] {
            let Some(val) = plugin.get(key) else {
                continue;
            };
            if val.is_null() {
                continue;
            }
            let Some(arr) = val.as_array() else {
                collector.problem(
                    "plugins",
                    format!("{manifest_rel}: \"{key}\" must be an array"),
                );
                continue;
            };
            for item in arr {
                let Some(entry) = item.as_str() else {
                    collector.problem(
                        "plugins",
                        format!("{manifest_rel}: {key} entry must be a string"),
                    );
                    continue;
                };
                match ws.confine(entry) {
                    Ok(target) if target.exists() => {}
                    _ => collector.problem(
                        "plugins",
                        format!("{manifest_rel}: {key} entry \"{entry}\" does not exist"),
                    ),
                }
            }
        }

        parsed_plugins.push((manifest_rel, plugin));
    }
    parsed_plugins
}

fn check_harnesses(
    table: &IndexTable,
    parsed_plugins: &[(String, serde_json::Value)],
    collector: &mut Collector,
) {
    for row in &table.rows {
        validate_harness_tokens(
            &format!("INDEX.md row for {}", row.path),
            &row.harnesses,
            collector,
        );
    }

    for (manifest_rel, plugin) in parsed_plugins {
        let Some(harnesses_val) = plugin.get("harnesses") else {
            continue;
        };
        if harnesses_val.is_null() {
            continue;
        }
        let Some(arr) = harnesses_val.as_array() else {
            collector.problem(
                "harnesses",
                format!("{manifest_rel}: \"harnesses\" must be an array"),
            );
            continue;
        };
        for item in arr {
            let Some(token) = item.as_str() else {
                collector.problem(
                    "harnesses",
                    format!("{manifest_rel}: harnesses entries must be strings"),
                );
                continue;
            };
            validate_harness_tokens(manifest_rel, token, collector);
        }
    }
}

fn validate_harness_tokens(source: &str, raw: &str, collector: &mut Collector) {
    for part in raw.split(',') {
        let token = part.trim().to_ascii_lowercase();
        if token.is_empty() || token == "—" || token == "-" {
            continue;
        }
        if !HARNESS_NAMES.contains(&token.as_str()) {
            collector.problem(
                "harnesses",
                format!(
                    "{source}: unknown harness \"{token}\" — expected {}",
                    HARNESS_NAMES.join(" or ")
                ),
            );
        }
    }
}

fn check_statuses(
    table: &IndexTable,
    loaded_profiles: &[(String, Profile)],
    collector: &mut Collector,
) {
    for (path, raw_status) in table.invalid_statuses() {
        collector.problem(
            "status",
            format!(
                "INDEX.md row for {path}: unknown status \"{raw_status}\" — expected active, trial, deprecated"
            ),
        );
    }

    for (profile_name, profile) in loaded_profiles {
        let groups = [
            (AssetType::Skill, &profile.skills),
            (AssetType::Agent, &profile.agents),
            (AssetType::Mcp, &profile.mcp),
        ];
        for (asset_type, entries) in groups {
            for entry in entries {
                if entry == "*" {
                    continue;
                }
                let asset_path = Catalog::path_of(asset_type, entry);
                if table.status_for(&asset_path) == Some(Status::Deprecated) {
                    collector.problem(
                        "status",
                        format!(
                            "profiles/{profile_name}.json: selects {asset_path}, which is deprecated — remove it from the profile"
                        ),
                    );
                }
            }
        }
    }
}

fn check_profiles(
    ws: &Workspace,
    profile_names: &[String],
    existing_assets: &HashSet<(AssetType, String)>,
    collector: &mut Collector,
) -> Vec<(String, Profile)> {
    let mut loaded = Vec::with_capacity(profile_names.len());
    for profile_name in profile_names {
        let asset_path = format!("profiles/{profile_name}.json");
        match Profile::load(ws, profile_name) {
            Err(err) => collector.problem("profiles", err.to_string()),
            Ok(profile) => {
                if profile
                    .description
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(str::is_empty)
                {
                    collector.warning(
                        "profiles",
                        format!("{asset_path}: a description helps pick between profiles"),
                    );
                }
                let groups = [
                    (AssetType::Skill, "skills", &profile.skills),
                    (AssetType::Agent, "agents", &profile.agents),
                    (AssetType::Mcp, "mcp", &profile.mcp),
                ];
                for (asset_type, key, entries) in groups {
                    for entry in entries {
                        if entry == "*" {
                            continue;
                        }
                        if !asset_exists_fast(ws, existing_assets, asset_type, entry) {
                            collector.problem(
                                "profiles",
                                format!("{asset_path}: {key} entry \"{entry}\" does not exist"),
                            );
                        }
                    }
                }
                loaded.push((profile_name.clone(), profile));
            }
        }
    }
    loaded
}

fn list_eval_markdown_files(ws: &Workspace, subdir: &str) -> Vec<(String, String)> {
    let Ok(dir) = ws.confine(subdir) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut files = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        if name_str.starts_with('_') || name_str.starts_with('.') || name_str == "README.md" {
            continue;
        }
        let Some(stem) = name_str.strip_suffix(".md") else {
            continue;
        };
        if stem.is_empty() {
            continue;
        }
        let rel = format!("{subdir}/{name_str}");
        if let Ok(confined) = ws.confine(&rel)
            && confined.is_file()
        {
            files.push((stem.to_string(), rel));
        }
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    files
}

fn validate_eval_asset(
    ws: &Workspace,
    rule: &str,
    file_rel: &str,
    asset: Option<&str>,
    existing_assets: &HashSet<(AssetType, String)>,
    collector: &mut Collector,
) {
    let Some(asset) = asset.map(str::trim).filter(|s| !s.is_empty()) else {
        collector.problem(
            rule,
            format!("{file_rel}: frontmatter needs \"asset: skills/<name>\""),
        );
        return;
    };

    let parts: Vec<&str> = asset.split('/').collect();
    let valid = parts.len() == 2
        && match parts[0] {
            "skills" => asset_exists_fast(ws, existing_assets, AssetType::Skill, parts[1]),
            "agents" => asset_exists_fast(ws, existing_assets, AssetType::Agent, parts[1]),
            _ => false,
        };
    if !valid {
        collector.problem(rule, format!("{file_rel}: unknown asset \"{asset}\""));
    }
}

fn has_markdown_section(text: &str, heading: &str) -> bool {
    text.split('\n')
        .any(|line| line.trim_end_matches(['\r', ' ', '\t']) == heading)
}

fn check_eval_tasks(
    ws: &Workspace,
    task_files: &[(String, String)],
    existing_assets: &HashSet<(AssetType, String)>,
    collector: &mut Collector,
) -> BTreeSet<String> {
    let mut tasked_assets = BTreeSet::new();
    for (_stem, rel_path) in task_files {
        let Ok(full) = ws.confine(rel_path) else {
            continue;
        };
        let text = match fs::read_to_string(&full) {
            Ok(text) => text,
            Err(err) => {
                collector.problem("eval tasks", format!("{rel_path}: failed to read ({err})"));
                continue;
            }
        };
        let fm = parse_frontmatter(&text);
        let asset = fm.as_ref().and_then(|m| m.get("asset").map(String::as_str));
        validate_eval_asset(
            ws,
            "eval tasks",
            rel_path,
            asset,
            existing_assets,
            collector,
        );
        if let Some(asset_val) = asset.map(str::trim).filter(|s| !s.is_empty()) {
            tasked_assets.insert(asset_val.to_string());
        }

        if !has_markdown_section(&text, "## Prompt") {
            collector.problem(
                "eval tasks",
                format!("{rel_path}: missing \"## Prompt\" section"),
            );
        }
        if !has_markdown_section(&text, "## Pass criteria") {
            collector.problem(
                "eval tasks",
                format!("{rel_path}: missing \"## Pass criteria\" section"),
            );
        }
    }
    tasked_assets
}

fn split_dated_result_stem(stem: &str) -> Option<&str> {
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
        stem.get(..split_idx)
    } else {
        None
    }
}

fn check_eval_evidence(
    ws: &Workspace,
    task_files: &[(String, String)],
    result_files: &[(String, String)],
    existing_assets: &HashSet<(AssetType, String)>,
    collector: &mut Collector,
) -> BTreeSet<String> {
    let mut result_assets = BTreeSet::new();
    let mut exact_recorded_tasks = BTreeSet::new();
    let mut undated_result_stems = Vec::new();

    for (stem, rel_path) in result_files {
        let Ok(full) = ws.confine(rel_path) else {
            continue;
        };
        let text = match fs::read_to_string(&full) {
            Ok(text) => text,
            Err(err) => {
                collector.problem(
                    "eval evidence",
                    format!("{rel_path}: failed to read ({err})"),
                );
                continue;
            }
        };
        let fm = parse_frontmatter(&text);
        let asset = fm.as_ref().and_then(|m| m.get("asset").map(String::as_str));
        validate_eval_asset(
            ws,
            "eval evidence",
            rel_path,
            asset,
            existing_assets,
            collector,
        );
        if let Some(asset_val) = asset.map(str::trim).filter(|s| !s.is_empty()) {
            result_assets.insert(asset_val.to_string());
        }

        let is_filled = |key: &str| {
            fm.as_ref()
                .and_then(|m| m.get(key))
                .map(|s| s.trim())
                .is_some_and(|s| !s.is_empty() && !s.starts_with('<'))
        };
        if !is_filled("model") {
            collector.problem(
                "eval evidence",
                format!(
                    "{rel_path}: frontmatter needs \"model:\" — a result cannot be compared without it"
                ),
            );
        }
        if !is_filled("harness") {
            collector.problem(
                "eval evidence",
                format!(
                    "{rel_path}: frontmatter needs \"harness:\" — the same model in a different harness is a different result"
                ),
            );
        }

        if let Some(meta_task) = fm
            .as_ref()
            .and_then(|m| m.get("task"))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            exact_recorded_tasks.insert(meta_task.to_string());
        } else if let Some(dated_task) = split_dated_result_stem(stem) {
            exact_recorded_tasks.insert(dated_task.to_string());
        } else {
            undated_result_stems.push(stem.clone());
        }
    }

    let mut pending: Vec<String> = task_files
        .iter()
        .map(|(task, _)| task)
        .filter(|task| {
            !exact_recorded_tasks.contains(task.as_str())
                && !undated_result_stems
                    .iter()
                    .any(|stem| stem == *task || stem.starts_with(&format!("{task}-")))
        })
        .cloned()
        .collect();
    pending.sort();

    if !pending.is_empty() {
        let noun = if pending.len() == 1 {
            "task has"
        } else {
            "tasks have"
        };
        collector.note(
            "eval evidence",
            format!(
                "{} eval {noun} no recorded result yet ({}) — perac eval run <task>",
                pending.len(),
                pending.join(", ")
            ),
        );
    }

    result_assets
}

fn check_eval_coverage(
    skill_names: &[String],
    agent_names: &[String],
    cached_frontmatter: &BTreeMap<String, BTreeMap<String, String>>,
    tasked_assets: &BTreeSet<String>,
    result_assets: &BTreeSet<String>,
    collector: &mut Collector,
) {
    for (asset_type, dir_prefix, names) in [
        (AssetType::Skill, "skills", skill_names),
        (AssetType::Agent, "agents", agent_names),
    ] {
        for name in names {
            let key = format!("{dir_prefix}/{name}");
            if tasked_assets.contains(&key) || result_assets.contains(&key) {
                continue;
            }

            let entry_rel = Catalog::entry_of(asset_type, name);
            let waived = cached_frontmatter
                .get(&entry_rel)
                .and_then(|fm| fm.get("evals"))
                .is_some_and(|val| val.trim().eq_ignore_ascii_case("none"));

            if !waived {
                let asset_path = Catalog::path_of(asset_type, name);
                collector.problem(
                    "eval coverage",
                    format!(
                        "{asset_path}: no eval task, result or waiver — add evals/tasks/<name>.md, or \"evals: none\" in the frontmatter"
                    ),
                );
            }
        }
    }
}

fn check_cross_references(
    skill_names: &[String],
    agent_names: &[String],
    cached_contents: &BTreeMap<String, String>,
    existing_assets: &HashSet<(AssetType, String)>,
    collector: &mut Collector,
) {
    let entries = skill_names
        .iter()
        .map(|name| Catalog::entry_of(AssetType::Skill, name))
        .chain(
            agent_names
                .iter()
                .map(|name| Catalog::entry_of(AssetType::Agent, name)),
        );

    for rel_path in entries {
        let Some(text) = cached_contents.get(&rel_path) else {
            continue;
        };
        for caps in CROSS_REF_RE.captures_iter(text) {
            let dir = &caps[1];
            let name = &caps[2];
            let asset_type = match dir {
                "skills" => Some(AssetType::Skill),
                "agents" => Some(AssetType::Agent),
                "mcp" => Some(AssetType::Mcp),
                "plugins" => Some(AssetType::Plugin),
                _ => None,
            };
            let exists =
                asset_type.is_some_and(|t| existing_assets.contains(&(t, name.to_string())));
            if !exists {
                collector.problem(
                    "cross-references",
                    format!("{rel_path}: references {dir}/{name}, which does not exist"),
                );
            }
        }
    }
}

/// Returns `true` if `file_name` is a `.env` or `.env.*` file (excluding safe templates).
pub(crate) fn is_restricted_env_file_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    if lower == ".env" {
        return true;
    }
    if lower.starts_with(".env.") {
        return !matches!(
            lower.as_str(),
            ".env.example" | ".env.template" | ".env.sample"
        );
    }
    false
}

/// Returns `true` if `file_name` is a `*.local.json` override file.
pub(crate) fn is_local_override_file_name(file_name: &str) -> bool {
    file_name.to_ascii_lowercase().ends_with(".local.json")
}

fn is_walkable_entry(entry: &DirEntry) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    if entry.file_type().is_symlink() {
        return false;
    }
    let Some(name) = entry.file_name().to_str() else {
        return false;
    };
    if name.starts_with('.')
        && name != ".github"
        && !(entry.file_type().is_file() && is_restricted_env_file_name(name))
    {
        return false;
    }
    if entry.file_type().is_dir() && SCAN_SKIP_DIRS.contains(&name) {
        return false;
    }
    true
}

fn check_workspace_hygiene(
    ws: &Workspace,
    cached_contents: &BTreeMap<String, String>,
    collector: &mut Collector,
) {
    let mut walked = Vec::new();
    for entry in WalkDir::new(ws.root())
        .follow_links(false)
        .into_iter()
        .filter_entry(is_walkable_entry)
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let abs = entry.path().to_path_buf();
        let rel = ws.rel(&abs);
        let file_name = entry.file_name().to_string_lossy().into_owned();
        walked.push((rel, abs, file_name));
    }
    walked.sort_by(|a, b| a.0.cmp(&b.0));

    let mut flagged_env_paths = HashSet::new();
    for (rel_path, abs_path, file_name) in walked {
        if is_restricted_env_file_name(&file_name) {
            flagged_env_paths.insert(rel_path.clone());
            collector.problem(
                "env files",
                format!("{rel_path}: secrets belong outside the repo or in *.local.json"),
            );
            continue;
        }

        if is_local_override_file_name(&file_name) {
            collector.problem(
                "local overrides",
                format!("{rel_path}: local override in the repo — it is meant to stay untracked"),
            );
        }

        let ext = abs_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();

        let check_secret = SECRET_EXTS.contains(&ext.as_str());
        let check_machine_path = MACHINE_PATH_EXTS.contains(&ext.as_str());
        if !check_secret && !check_machine_path {
            continue;
        }

        let bytes;
        let text: Cow<'_, str> = if let Some(cached) = cached_contents.get(&rel_path) {
            Cow::Borrowed(cached.as_str())
        } else {
            let Ok(raw) = fs::read(&abs_path) else {
                continue;
            };
            bytes = raw;
            String::from_utf8_lossy(&bytes)
        };

        if check_secret && SECRET_RE.is_match(&text) {
            collector.problem(
                "secrets",
                format!("{rel_path}: looks like a committed credential"),
            );
        }

        if check_machine_path && (WINDOWS_HOME_RE.is_match(&text) || UNIX_HOME_RE.is_match(&text)) {
            collector.problem(
                "machine paths",
                format!("{rel_path}: machine-specific absolute path — use ~ or <path to repo>"),
            );
        }
    }

    for env_file in [".env", ".env.local"] {
        if flagged_env_paths.contains(env_file) {
            continue;
        }
        match ws.confine(env_file) {
            Ok(path) if path.exists() => collector.problem(
                "env files",
                format!("{env_file}: secrets belong outside the repo or in *.local.json"),
            ),
            Err(PeracError::PathConfinement(_)) => collector.problem(
                "env files",
                format!("{env_file}: secrets belong outside the repo or in *.local.json"),
            ),
            _ => {}
        }
    }
}
