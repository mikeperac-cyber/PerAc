use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::starter::EMPTY_INDEX_MD;
use crate::{
    AssetType, Catalog, HARNESS_NAMES, IndexRow, IndexTable, PeracError, Status, Workspace,
};

/// Parameters controlling [`create_asset`] generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScaffoldOptions {
    pub asset_type: AssetType,
    pub name: String,
    pub description: String,
    pub harnesses: Vec<String>,
    pub with_eval: bool,
}

/// Summary of files created or updated by [`create_asset`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScaffoldResult {
    pub path: String,
    pub entry_file: String,
    pub eval_task: Option<String>,
    pub route_file: Option<String>,
    pub index_updated: bool,
}

struct RollbackGuard {
    created_files: Vec<PathBuf>,
    created_dirs: Vec<PathBuf>,
    restores: Vec<(PathBuf, Option<String>)>,
    committed: bool,
}

impl RollbackGuard {
    fn new() -> Self {
        Self {
            created_files: Vec::new(),
            created_dirs: Vec::new(),
            restores: Vec::new(),
            committed: false,
        }
    }

    fn commit(&mut self) {
        self.committed = true;
    }
}

impl Drop for RollbackGuard {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        for file in self.created_files.iter().rev() {
            let _ = fs::remove_file(file);
        }
        for dir in self.created_dirs.iter().rev() {
            let _ = fs::remove_dir_all(dir);
        }
        for (path, original) in self.restores.iter().rev() {
            match original {
                Some(content) => {
                    let _ = fs::write(path, content);
                }
                None => {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }
}

/// Scaffolds a check-clean skill, agent, or plugin bundle inside `ws`, updates `INDEX.md`,
/// and optionally creates an initial eval task and routing case.
pub fn create_asset(ws: &Workspace, opts: &ScaffoldOptions) -> Result<ScaffoldResult, PeracError> {
    if opts.asset_type == AssetType::Mcp {
        let target_hint = if Catalog::is_valid_name(opts.name.trim()) {
            opts.name.trim()
        } else {
            "<name>"
        };
        return Err(PeracError::Validation(format!(
            "MCP servers cannot be scaffolded via `create_asset` — create a standalone Rust binary or use the mcp/{target_hint} manifest template (Cargo.toml or package.json + README.md)"
        )));
    }

    let name = opts.name.trim();
    if !Catalog::is_valid_name(name) {
        return Err(PeracError::Validation(format!(
            "invalid {} name \"{}\" — expected ^[a-z0-9][a-z0-9-]*$",
            opts.asset_type.as_str(),
            opts.name
        )));
    }

    let desc: String = opts
        .description
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if desc.is_empty() {
        return Err(PeracError::Validation(
            "description cannot be empty".to_string(),
        ));
    }

    if matches!(opts.asset_type, AssetType::Skill | AssetType::Agent) {
        let prefix: String = desc.chars().take(8).collect();
        if !prefix.eq_ignore_ascii_case("use when") {
            return Err(PeracError::Validation(format!(
                "{} description must start with \"Use when\" — it is the routing signal",
                opts.asset_type.as_str()
            )));
        }
    }

    let harnesses = validate_harnesses(&opts.harnesses)?;
    let harnesses_cell = if harnesses.is_empty() {
        "—".to_string()
    } else {
        harnesses.join(", ")
    };

    let asset_path = Catalog::path_of(opts.asset_type, name);
    let entry_rel = Catalog::entry_of(opts.asset_type, name);

    let _cat_dir = ws.confine(opts.asset_type.dir_name())?;
    let asset_abs = ws.confine(&asset_path)?;
    let entry_abs = ws.confine(&entry_rel)?;
    if fs::symlink_metadata(&asset_abs).is_ok() || fs::symlink_metadata(&entry_abs).is_ok() {
        return Err(PeracError::Validation(format!(
            "{asset_path} already exists"
        )));
    }

    let index_abs = ws.confine("INDEX.md")?;
    let orig_index = if index_abs.exists() {
        Some(fs::read_to_string(&index_abs)?)
    } else {
        None
    };
    let mut table = match orig_index.as_deref() {
        Some(content) => IndexTable::parse(content),
        None => IndexTable::parse(EMPTY_INDEX_MD),
    };
    if table.has_path(&asset_path) {
        return Err(PeracError::Validation(format!(
            "INDEX.md already contains a row for {asset_path}"
        )));
    }

    let want_eval =
        opts.with_eval && matches!(opts.asset_type, AssetType::Skill | AssetType::Agent);
    let eval_task_rel = want_eval.then(|| format!("evals/tasks/{name}.md"));
    let eval_task_abs = if let Some(ref rel) = eval_task_rel {
        let _tasks_dir = ws.confine("evals/tasks")?;
        let abs = ws.confine(rel)?;
        if fs::symlink_metadata(&abs).is_ok() {
            return Err(PeracError::Validation(format!("{rel} already exists")));
        }
        Some(abs)
    } else {
        None
    };

    let route_rel = want_eval.then(|| "evals/routes/custom.md".to_string());
    let (route_abs, orig_route) = if let Some(ref rel) = route_rel {
        let _routes_dir = ws.confine("evals/routes")?;
        let abs = ws.confine(rel)?;
        let existing = if abs.exists() {
            Some(fs::read_to_string(&abs)?)
        } else {
            None
        };
        (Some(abs), existing)
    } else {
        (None, None)
    };

    let mut guard = RollbackGuard::new();

    match opts.asset_type {
        AssetType::Skill => {
            fs::create_dir_all(&asset_abs)?;
            guard.created_dirs.push(asset_abs.clone());
            let content = render_skill_markdown(name, &desc, !want_eval);
            fs::write(&entry_abs, content)?;
        }
        AssetType::Agent => {
            if let Some(parent) = entry_abs.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&entry_abs, render_agent_markdown(name, &desc, !want_eval))?;
            guard.created_files.push(entry_abs.clone());
        }
        AssetType::Plugin => {
            fs::create_dir_all(&asset_abs)?;
            guard.created_dirs.push(asset_abs.clone());

            let manifest = json!({
                "name": name,
                "version": "0.1.0",
                "description": desc,
                "harnesses": harnesses,
                "skills": [],
                "agents": [],
                "mcp": [],
            });
            let mut manifest_str = serde_json::to_string_pretty(&manifest)?;
            manifest_str.push('\n');
            fs::write(&entry_abs, manifest_str)?;

            let readme_abs = ws.confine(&format!("{asset_path}/README.md"))?;
            fs::write(&readme_abs, render_plugin_readme(name, &desc))?;
        }
        AssetType::Mcp => unreachable!("Mcp returned earlier"),
    }

    if let (Some(task_abs), Some(r_abs)) = (eval_task_abs.as_ref(), route_abs.as_ref()) {
        let asset_ref = format!("{}/{name}", opts.asset_type.dir_name());
        if let Some(parent) = task_abs.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(task_abs, render_eval_task_markdown(name, &asset_ref, &desc))?;
        guard.created_files.push(task_abs.clone());

        if let Some(parent) = r_abs.parent() {
            fs::create_dir_all(parent)?;
        }
        let trigger = derive_route_trigger(name, &desc);
        let route_line = format!("- {trigger} -> {asset_ref}\n");
        let updated_routes = match orig_route.as_deref() {
            Some(existing) => {
                let mut out = existing.replace("\r\n", "\n");
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&route_line);
                out
            }
            None => format!("# Custom routing cases\n\n{route_line}"),
        };
        guard.restores.push((r_abs.clone(), orig_route));
        fs::write(r_abs, updated_routes)?;
    }

    let index_updated = table.append_row(IndexRow {
        asset_type: opts.asset_type.as_str().to_string(),
        name: name.to_string(),
        path: asset_path.clone(),
        description: desc,
        harnesses: harnesses_cell,
        status: Status::Active,
    });
    guard.restores.push((index_abs, orig_index));
    table.save(ws)?;

    guard.commit();

    Ok(ScaffoldResult {
        path: asset_path,
        entry_file: entry_rel,
        eval_task: eval_task_rel,
        route_file: route_rel,
        index_updated,
    })
}

fn validate_harnesses(raw: &[String]) -> Result<Vec<String>, PeracError> {
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();
    for item in raw {
        let token = item.trim().to_ascii_lowercase();
        if token.is_empty() {
            return Err(PeracError::Validation(
                "harness name cannot be empty".to_string(),
            ));
        }
        if !HARNESS_NAMES.contains(&token.as_str()) {
            return Err(PeracError::Validation(format!(
                "unknown harness \"{token}\" — expected {}",
                HARNESS_NAMES.join(", ")
            )));
        }
        if seen.insert(token.clone()) {
            ordered.push(token);
        }
    }
    Ok(ordered)
}

fn title_case(slug: &str) -> String {
    slug.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => {
                    let mut word = first.to_uppercase().to_string();
                    word.push_str(chars.as_str());
                    word
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn render_skill_markdown(name: &str, desc: &str, include_waiver: bool) -> String {
    let title = title_case(name);
    let waiver_line = if include_waiver { "evals: none\n" } else { "" };
    let trigger = derive_route_trigger(name, desc);

    format!(
        "---\n\
         name: {name}\n\
         description: {desc}\n\
         {waiver_line}\
         ---\n\n\
         # {title}\n\n\
         {desc}\n\n\
         ## When to use\n\n\
         - {trigger}\n\n\
         ## Process\n\n\
         1. Inspect the relevant workspace files, constraints, and existing patterns.\n\
         2. Apply the {name} steps systematically and verify each invariant.\n\
         3. Summarize concrete outcomes, affected files, and checks run.\n\n\
         ## Output\n\n\
         - Concise report of findings, edits made, and verification results.\n"
    )
}

fn render_agent_markdown(name: &str, desc: &str, include_waiver: bool) -> String {
    let waiver_line = if include_waiver { "evals: none\n" } else { "" };

    format!(
        "---\n\
         name: {name}\n\
         description: {desc}\n\
         tools: Read, Grep, Glob\n\
         model: inherit\n\
         {waiver_line}\
         ---\n\n\
         # Role\n\n\
         {desc}\n\n\
         ## Process\n\n\
         1. Inspect only the files and commands needed for the assigned task.\n\
         2. Verify claims directly against observed file contents or tool outputs.\n\
         3. Return a prioritized summary with exact paths and concrete evidence.\n\n\
         ## Rules\n\n\
         - Stay within the assigned scope; do not mutate unrelated state.\n\
         - Report missing evidence or unverified checks explicitly instead of guessing.\n"
    )
}

fn render_plugin_readme(name: &str, desc: &str) -> String {
    let title = title_case(name);
    format!(
        "# {title}\n\n\
         {desc}\n\n\
         ## Bundle contents\n\n\
         Add workspace-relative asset paths to `plugin.json` under `skills`, `agents`, and `mcp`.\n"
    )
}

fn render_eval_task_markdown(name: &str, asset_ref: &str, desc: &str) -> String {
    let trigger = derive_route_trigger(name, desc);
    format!(
        "---\n\
         asset: {asset_ref}\n\
         repeats: 1\n\
         ---\n\n\
         # Task: {name}\n\n\
         ## Prompt\n\n\
         Apply the requested workflow to this situation: {trigger}.\n\n\
         ## Pass criteria\n\n\
         - Follows the {name} process cleanly without fabricating files or command results.\n\
         - Produces concrete, verifiable output matching the task constraints.\n"
    )
}

pub(crate) fn derive_route_trigger(name: &str, desc: &str) -> String {
    let lower_prefix: String = desc.chars().take(8).collect();
    let remainder = desc.get(lower_prefix.len()..).unwrap_or("");
    let is_use_when_boundary = remainder.is_empty()
        || remainder.starts_with(char::is_whitespace)
        || remainder.starts_with([':', '-', '—', ',']);
    let without_prefix = if lower_prefix.eq_ignore_ascii_case("use when") && is_use_when_boundary {
        remainder.trim()
    } else {
        desc.trim()
    };

    let stripped = without_prefix
        .trim_start_matches([':', '-', '—', ','])
        .trim();
    let clause = stripped
        .split(" — ")
        .next()
        .unwrap_or(stripped)
        .split('.')
        .next()
        .unwrap_or(stripped)
        .trim();

    let sanitized = clause
        .replace("->", "to")
        .replace('→', "to")
        .trim_end_matches('.')
        .trim()
        .to_string();

    if sanitized.is_empty() {
        format!("help with {}", name.replace('-', " "))
    } else {
        sanitized
    }
}
