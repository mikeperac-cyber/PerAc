use std::fmt;
use std::fs;
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::Command;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::{
    AssetType, BudgetItem, Catalog, Collision, IndexTable, PeracError, Status, Workspace, audit,
    budget, checks,
    guide::{self, GuideOptions},
    text,
};

/// MCP protocol version advertised during `initialize`.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

const ASSET_DIRS: &[&str] = &["skills", "agents", "mcp", "plugins"];
const DEFAULT_FIND_LIMIT: usize = 5;
const MAX_FIND_LIMIT: usize = 50;
const DEFAULT_RECOMMEND_LIMIT: usize = 5;
const MAX_RECOMMEND_LIMIT: usize = 20;
const DEFAULT_RESOLVE_LIMIT: usize = 3;
const MAX_RESOLVE_LIMIT: usize = 10;
const DEFAULT_STALE_DAYS: u64 = 90;
const DEFAULT_THRESHOLD: f64 = 0.5;
const DEFAULT_CHANGELOG_LIMIT: usize = 10;
const MAX_CHANGELOG_LIMIT: usize = 100;

#[derive(Debug, Serialize)]
struct AssetMatch {
    path: String,
    #[serde(rename = "type")]
    asset_type: AssetType,
    name: String,
    description: String,
    score: f64,
}

#[derive(Debug, Serialize)]
struct AssetBudgetResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    profile: Option<String>,
    #[serde(rename = "totalTokens")]
    total_tokens: usize,
    assets: Vec<BudgetItem>,
    collisions: Vec<Collision>,
}

#[derive(Debug, Serialize)]
struct CommitEntry {
    hash: String,
    date: String,
    subject: String,
}

#[derive(Debug, Serialize)]
struct ResolvedSkillMatch {
    path: String,
    #[serde(rename = "type")]
    asset_type: AssetType,
    name: String,
    description: String,
    confidence: f64,
    matched_terms: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
}

#[derive(Debug, Serialize)]
struct ResolveSkillResponse {
    query: String,
    matches: Vec<ResolvedSkillMatch>,
    workflow: Vec<crate::WorkflowStep>,
    ambiguity_warning: Option<String>,
}

/// Serves newline-delimited JSON-RPC 2.0 MCP requests over `reader` and `writer` until EOF.
///
/// Only the 9 read-only PerAc catalogue, audit, resolution, and guidance tools are exposed. Every
/// response line is flushed immediately so live stdio clients never deadlock.
pub fn serve_stdio<R: BufRead, W: Write>(
    ws: &Workspace,
    mut reader: R,
    mut writer: W,
) -> Result<(), PeracError> {
    let mut line = String::new();
    loop {
        line.clear();
        let bytes_read = reader.read_line(&mut line)?;
        if bytes_read == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(msg) => handle_message(ws, &msg),
            Err(err) => Some(error_response(
                Value::Null,
                -32700,
                format!("parse error: {err}"),
            )),
        };

        if let Some(resp) = response {
            let encoded = serde_json::to_string(&resp)?;
            writeln!(writer, "{encoded}")?;
            writer.flush()?;
        }
    }
    Ok(())
}

fn handle_message(ws: &Workspace, msg: &Value) -> Option<Value> {
    let Some(obj) = msg.as_object() else {
        return Some(error_response(
            Value::Null,
            -32600,
            "invalid request: expected JSON object",
        ));
    };

    let id = obj.get("id").cloned();

    if let Some(version) = obj.get("jsonrpc")
        && version != "2.0"
    {
        return id.map(|req_id| {
            error_response(req_id, -32600, "invalid request: jsonrpc must be \"2.0\"")
        });
    }

    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return id.map(|req_id| {
            error_response(req_id, -32600, "invalid request: missing string method")
        });
    };

    // JSON-RPC notifications omit `id` and never emit a response.
    let req_id = id?;

    let reply = match method {
        "initialize" => ok_response(
            req_id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "perac",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        ),
        "ping" => ok_response(req_id, json!({})),
        "tools/list" => ok_response(req_id, json!({ "tools": tool_definitions() })),
        "tools/call" => handle_tools_call(ws, req_id, obj.get("params")),
        _ => error_response(req_id, -32601, format!("method not found: {method}")),
    };
    Some(reply)
}

fn handle_tools_call(ws: &Workspace, req_id: Value, params: Option<&Value>) -> Value {
    let Some(params_obj) = params.and_then(Value::as_object) else {
        return error_response(req_id, -32602, "invalid params: expected object");
    };
    let Some(name) = params_obj.get("name").and_then(Value::as_str) else {
        return error_response(req_id, -32602, "invalid params: missing tool name");
    };

    let empty = Map::new();
    let args = match params_obj.get("arguments") {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(map)) => map,
        Some(_) => {
            return error_response(
                req_id,
                -32602,
                "invalid params: arguments must be an object",
            );
        }
    };

    let result = match name {
        "find_asset" => call_find_asset(ws, args),
        "read_asset" => call_read_asset(ws, args),
        "asset_budget" => call_asset_budget(ws, args),
        "asset_changelog" => call_asset_changelog(ws, args),
        "check_workspace" => call_check_workspace(ws),
        "audit_workspace" => call_audit_workspace(ws),
        "guide_workspace" => call_guide_workspace(ws, args),
        "recommend_workflow" => call_recommend_workflow(ws, args),
        "resolve_skill" => call_resolve_skill(ws, args),
        _ => tool_raw_error(format!("unknown tool: {name}")),
    };
    ok_response(req_id, result)
}

fn call_find_asset(ws: &Workspace, args: &Map<String, Value>) -> Value {
    let Some(query) = args.get("query").and_then(Value::as_str) else {
        return tool_error("query is required and must be a string");
    };
    if query.trim().is_empty() {
        return tool_error("query must not be empty");
    }

    let limit = match parse_optional_limit(args.get("limit"), DEFAULT_FIND_LIMIT, MAX_FIND_LIMIT) {
        Ok(limit) => limit,
        Err(msg) => return tool_error(msg),
    };

    let query_tokens = text::token_set(query);
    if query_tokens.is_empty() {
        return match serde_json::to_string_pretty(&Vec::<AssetMatch>::new()) {
            Ok(text) => tool_ok(text),
            Err(err) => tool_error(err),
        };
    }

    let table = IndexTable::load(ws).ok();
    let mut ranked: Vec<(f64, AssetMatch)> = Vec::new();

    for asset in Catalog::assets(ws) {
        if table.as_ref().and_then(|t| t.status_for(&asset.path)) == Some(Status::Deprecated) {
            continue;
        }
        let name_tokens = text::token_set(&asset.name.replace('-', " "));
        let desc_tokens = text::token_set(&asset.description);
        let mut combined_tokens = name_tokens.clone();
        combined_tokens.extend(desc_tokens.iter().cloned());

        let combined_cov = text::coverage(&query_tokens, &combined_tokens);
        let name_cov = text::coverage(&query_tokens, &name_tokens);
        let combined_jac = text::jaccard(&query_tokens, &combined_tokens);
        let raw_score = combined_cov * 2.0 + name_cov + combined_jac * 0.5;
        if raw_score <= 0.0 {
            continue;
        }
        let score = (raw_score * 10_000.0).round() / 10_000.0;
        ranked.push((
            raw_score,
            AssetMatch {
                path: asset.path,
                asset_type: asset.asset_type,
                name: asset.name,
                description: asset.description,
                score,
            },
        ));
    }

    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
    ranked.truncate(limit);

    let matches: Vec<AssetMatch> = ranked.into_iter().map(|(_, item)| item).collect();
    match serde_json::to_string_pretty(&matches) {
        Ok(body) => tool_ok(body),
        Err(err) => tool_error(err),
    }
}

fn call_read_asset(ws: &Workspace, args: &Map<String, Value>) -> Value {
    let Some(raw_path) = args.get("path").and_then(Value::as_str) else {
        return tool_error("path is required and must be a string");
    };

    let target = match resolve_readable_asset_path(ws, raw_path) {
        Ok(path) => path,
        Err(msg) => return tool_error(msg),
    };

    match fs::read_to_string(target) {
        Ok(content) => tool_ok(content),
        Err(err) => tool_error(format!("failed to read {raw_path}: {err}")),
    }
}

fn resolve_readable_asset_path(
    ws: &Workspace,
    raw_path: &str,
) -> Result<std::path::PathBuf, String> {
    let initial = ws.confine(raw_path).map_err(|e| e.to_string())?;
    let rel = ws.rel(&initial);
    let parts: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 || !ASSET_DIRS.contains(&parts[0]) {
        return Err(format!(
            "path \"{raw_path}\" must point inside skills/, agents/, mcp/, or plugins/"
        ));
    }

    let resolved_rel = if parts.len() == 2 && !initial.is_file() {
        match parts[0] {
            "skills" => format!("skills/{}/SKILL.md", parts[1]),
            "agents" => {
                if parts[1].ends_with(".md") {
                    rel
                } else {
                    format!("agents/{}.md", parts[1])
                }
            }
            "mcp" => {
                let mcp_json = format!("mcp/{}/mcp.json", parts[1]);
                let pkg = format!("mcp/{}/package.json", parts[1]);
                let cargo = format!("mcp/{}/Cargo.toml", parts[1]);
                if ws.confine(&mcp_json).is_ok_and(|p| p.is_file()) {
                    mcp_json
                } else if ws.confine(&pkg).is_ok_and(|p| p.is_file()) {
                    pkg
                } else if ws.confine(&cargo).is_ok_and(|p| p.is_file()) {
                    cargo
                } else {
                    mcp_json
                }
            }
            "plugins" => format!("plugins/{}/plugin.json", parts[1]),
            _ => unreachable!(),
        }
    } else {
        rel
    };

    let confined = ws.confine(&resolved_rel).map_err(|e| e.to_string())?;
    if !confined.is_file() {
        return Err(format!("asset not found: {raw_path}"));
    }

    ensure_canonical_in_asset_dir(ws, &confined, raw_path)?;
    Ok(confined)
}

fn is_in_asset_dir(rel: &str) -> bool {
    let mut parts = rel.split('/').filter(|s| !s.is_empty());
    let Some(first) = parts.next() else {
        return false;
    };
    ASSET_DIRS.contains(&first) && parts.next().is_some()
}

fn ensure_canonical_in_asset_dir(
    ws: &Workspace,
    confined: &Path,
    raw_input: &str,
) -> Result<(), String> {
    let canon = fs::canonicalize(confined).map_err(|e| e.to_string())?;
    if !canon.starts_with(ws.canonical_root()) {
        return Err(format!("path \"{raw_input}\" escapes workspace root"));
    }
    let canon_rel = ws.rel(&canon);
    if !is_in_asset_dir(&canon_rel) {
        return Err(format!(
            "path \"{raw_input}\" resolves outside asset directories"
        ));
    }
    Ok(())
}

fn call_asset_budget(ws: &Workspace, args: &Map<String, Value>) -> Value {
    let profile_opt = match args.get("profile") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => return tool_error("profile must be a string"),
    };

    let threshold = match args.get("threshold") {
        None | Some(Value::Null) => DEFAULT_THRESHOLD,
        Some(val) => {
            let Some(num) = val.as_f64() else {
                return tool_error("threshold must be a number between 0 and 1");
            };
            if !num.is_finite() || !(0.0..=1.0).contains(&num) {
                return tool_error("threshold must be a number between 0 and 1");
            }
            num
        }
    };

    let measured = budget::measure(ws);
    let selected = match profile_opt {
        Some(profile) => match budget::for_profile(ws, &measured, profile) {
            Ok(items) => items,
            Err(err) => return tool_error(err),
        },
        None => measured,
    };

    let active = budget::carried(&selected);
    let total_tokens = budget::total(&active);
    let collisions = budget::collisions(&active, threshold);
    let response = AssetBudgetResponse {
        profile: profile_opt.map(str::to_string),
        total_tokens,
        assets: active,
        collisions,
    };

    match serde_json::to_string_pretty(&response) {
        Ok(body) => tool_ok(body),
        Err(err) => tool_error(err),
    }
}

fn call_asset_changelog(ws: &Workspace, args: &Map<String, Value>) -> Value {
    let since_opt = match args.get("since") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            if !is_valid_git_ref(s) {
                return tool_error(format!("invalid since ref \"{s}\""));
            }
            Some(s.as_str())
        }
        Some(_) => return tool_error("since must be a string"),
    };

    let limit = match parse_optional_limit(
        args.get("limit"),
        DEFAULT_CHANGELOG_LIMIT,
        MAX_CHANGELOG_LIMIT,
    ) {
        Ok(limit) => limit,
        Err(msg) => return tool_error(msg),
    };

    let asset_rel = match args.get("asset") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw_asset)) => match resolve_changelog_asset(ws, raw_asset) {
            Ok(rel) => Some(rel),
            Err(msg) => return tool_error(msg),
        },
        Some(_) => return tool_error("asset must be a string"),
    };

    let rev = match since_opt {
        Some(s) if s.contains("..") => s.to_string(),
        Some(s) => format!("{s}..HEAD"),
        None => "HEAD".to_string(),
    };
    let limit_str = limit.to_string();
    let pathspec = asset_rel.unwrap_or_else(|| ".".to_string());

    let output = match Command::new("git")
        .args([
            "log",
            "--format=%h%x1f%as%x1f%s",
            "-n",
            &limit_str,
            &rev,
            "--",
            &pathspec,
        ])
        .current_dir(ws.root())
        .output()
    {
        Ok(out) => out,
        Err(err) => return tool_error(format!("failed to invoke git: {err}")),
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        let msg = if detail.is_empty() {
            format!("git log failed with status {}", output.status)
        } else {
            format!("git log failed: {detail}")
        };
        return tool_error(msg);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut commits = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(3, '\x1f');
        let hash = parts.next().unwrap_or_default().to_string();
        let date = parts.next().unwrap_or_default().to_string();
        let subject = parts.next().unwrap_or_default().to_string();
        commits.push(CommitEntry {
            hash,
            date,
            subject,
        });
    }

    match serde_json::to_string_pretty(&json!({ "commits": commits })) {
        Ok(body) => tool_ok(body),
        Err(err) => tool_error(err),
    }
}

fn is_valid_git_ref(since: &str) -> bool {
    !since.is_empty()
        && !since.starts_with('-')
        && since.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'~' | b'^' | b'-')
        })
}

fn resolve_changelog_asset(ws: &Workspace, raw_asset: &str) -> Result<String, String> {
    let initial = ws.confine(raw_asset).map_err(|e| e.to_string())?;
    let rel = ws.rel(&initial);
    if rel.is_empty() {
        return Err(format!("invalid asset \"{raw_asset}\""));
    }

    if !rel.contains('/') {
        for &asset_type in AssetType::all() {
            if Catalog::exists(ws, asset_type, &rel) {
                return Ok(Catalog::path_of(asset_type, &rel));
            }
        }
        return Err(format!("unknown asset \"{raw_asset}\""));
    }

    let parts: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 || !ASSET_DIRS.contains(&parts[0]) {
        return Err(format!(
            "asset \"{raw_asset}\" must point inside skills/, agents/, mcp/, or plugins/"
        ));
    }

    let resolved_rel = if parts.len() == 2
        && parts[0] == "agents"
        && !parts[1].ends_with(".md")
        && !initial.exists()
    {
        format!("agents/{}.md", parts[1])
    } else {
        rel
    };

    let confined = ws.confine(&resolved_rel).map_err(|e| e.to_string())?;
    if !confined.exists() {
        return Err(format!("asset not found: {raw_asset}"));
    }
    ensure_canonical_in_asset_dir(ws, &confined, raw_asset)?;

    Ok(resolved_rel)
}

fn call_check_workspace(ws: &Workspace) -> Value {
    let report = checks::run(ws);
    match serde_json::to_string_pretty(&report) {
        Ok(body) => tool_ok(body),
        Err(err) => tool_error(err),
    }
}

fn call_audit_workspace(ws: &Workspace) -> Value {
    let report = match audit::scan_workspace(ws) {
        Ok(report) => report,
        Err(err) => return tool_error(err),
    };
    match serde_json::to_string_pretty(&report) {
        Ok(body) => tool_ok(body),
        Err(err) => tool_error(err),
    }
}

fn call_guide_workspace(ws: &Workspace, args: &Map<String, Value>) -> Value {
    let budget_limit = match args.get("budgetLimit") {
        None | Some(Value::Null) => None,
        Some(val) => {
            let Some(raw_u64) = val.as_u64() else {
                return tool_error("budgetLimit must be a positive integer");
            };
            let Ok(parsed) = usize::try_from(raw_u64) else {
                return tool_error("budgetLimit is too large");
            };
            if parsed == 0 {
                return tool_error("budgetLimit must be greater than 0");
            }
            Some(parsed)
        }
    };

    let include_usage = match args.get("includeUsage") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return tool_error("includeUsage must be a boolean"),
    };

    let stale_days = match args.get("staleDays") {
        None | Some(Value::Null) => DEFAULT_STALE_DAYS,
        Some(val) => match val.as_u64() {
            Some(days) => days,
            None => return tool_error("staleDays must be a non-negative integer"),
        },
    };

    let report = match guide::diagnose(
        ws,
        &GuideOptions {
            budget_limit,
            stale_days,
            include_usage,
            ..Default::default()
        },
    ) {
        Ok(report) => report,
        Err(err) => return tool_error(err),
    };

    match serde_json::to_string_pretty(&report) {
        Ok(body) => tool_ok(body),
        Err(err) => tool_error(err),
    }
}

fn call_recommend_workflow(ws: &Workspace, args: &Map<String, Value>) -> Value {
    let Some(task) = args.get("task").and_then(Value::as_str) else {
        return tool_error("task is required and must be a string");
    };
    if task.trim().is_empty() {
        return tool_error("task must not be empty");
    }

    let limit = match parse_optional_limit(
        args.get("limit"),
        DEFAULT_RECOMMEND_LIMIT,
        MAX_RECOMMEND_LIMIT,
    ) {
        Ok(limit) => limit,
        Err(msg) => return tool_error(msg),
    };

    let guidance = guide::recommend_for_task(ws, task, limit);
    match serde_json::to_string_pretty(&guidance) {
        Ok(body) => tool_ok(body),
        Err(err) => tool_error(err),
    }
}

fn call_resolve_skill(ws: &Workspace, args: &Map<String, Value>) -> Value {
    let Some(query) = args.get("query").and_then(Value::as_str) else {
        return tool_error("query is required and must be a string");
    };
    if query.trim().is_empty() {
        return tool_error("query must not be empty");
    }

    let limit =
        match parse_optional_limit(args.get("limit"), DEFAULT_RESOLVE_LIMIT, MAX_RESOLVE_LIMIT) {
            Ok(limit) => limit,
            Err(msg) => return tool_error(msg),
        };

    let include_body = match args.get("include_body") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(b)) => *b,
        Some(_) => return tool_error("include_body must be a boolean"),
    };

    let guidance = guide::recommend_for_task(ws, query, limit);
    let mut matches = Vec::with_capacity(guidance.recommendations.len());

    for rec in guidance.recommendations {
        let body = if include_body {
            let entry_rel = Catalog::entry_of(rec.asset_type, &rec.name);
            let confined = match ws.confine(&entry_rel) {
                Ok(path) => path,
                Err(err) => return tool_error(err),
            };
            if let Err(msg) = ensure_canonical_in_asset_dir(ws, &confined, &rec.path) {
                return tool_error(msg);
            }
            match fs::read_to_string(&confined) {
                Ok(content) => Some(content),
                Err(err) => return tool_error(format!("failed to read {}: {err}", rec.path)),
            }
        } else {
            None
        };

        matches.push(ResolvedSkillMatch {
            path: rec.path,
            asset_type: rec.asset_type,
            name: rec.name,
            description: rec.description,
            confidence: rec.confidence,
            matched_terms: rec.matched_terms,
            body,
        });
    }

    let response = ResolveSkillResponse {
        query: guidance.task,
        matches,
        workflow: guidance.workflow,
        ambiguity_warning: guidance.ambiguity_warning,
    };

    match serde_json::to_string_pretty(&response) {
        Ok(body) => tool_ok(body),
        Err(err) => tool_error(err),
    }
}

fn parse_optional_limit(val: Option<&Value>, default: usize, max: usize) -> Result<usize, String> {
    let Some(raw) = val else {
        return Ok(default);
    };
    if raw.is_null() {
        return Ok(default);
    }
    let Some(n) = raw.as_i64() else {
        if raw.as_u64().is_some() {
            return Ok(max);
        }
        return Err("limit must be a positive integer".to_string());
    };
    if n < 1 {
        return Err("limit must be at least 1".to_string());
    }
    let parsed = usize::try_from(n).unwrap_or(max);
    Ok(parsed.clamp(1, max))
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "find_asset",
            "description": "Rank active catalogue skills, agents, MCP servers, and plugins against a plain-text query.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Plain-text task or capability query to match against the catalogue."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_FIND_LIMIT,
                        "default": DEFAULT_FIND_LIMIT,
                        "description": "Maximum number of matches to return (1-50, default 5)."
                    }
                },
                "required": ["query"],
                "additionalProperties": false
            }
        },
        {
            "name": "read_asset",
            "description": "Read the file contents of a skill, agent, MCP server, or plugin asset inside the workspace.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Workspace-relative asset path such as skills/code-review or agents/asset-auditor."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        },
        {
            "name": "asset_budget",
            "description": "Measure standing context token cost and description overlap collisions across the catalogue or one profile.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "profile": {
                        "type": "string",
                        "description": "Optional profile name to filter by (for example: build)."
                    },
                    "threshold": {
                        "type": "number",
                        "minimum": 0.0,
                        "maximum": 1.0,
                        "default": DEFAULT_THRESHOLD,
                        "description": "Minimum Jaccard similarity threshold for collision detection (default 0.5)."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "asset_changelog",
            "description": "List recent git commits touching the workspace or a specific asset, newest first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "asset": {
                        "type": "string",
                        "description": "Optional asset name (code-review) or relative path (skills/code-review)."
                    },
                    "since": {
                        "type": "string",
                        "description": "Optional git ref (tag, branch, or commit) to show commits since."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_CHANGELOG_LIMIT,
                        "default": DEFAULT_CHANGELOG_LIMIT,
                        "description": "Maximum number of commits to return (1-100, default 10)."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "check_workspace",
            "description": "Run workspace validation rules and return problems, warnings, notes, and structured findings as JSON.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "audit_workspace",
            "description": "Run the static zero-LLM security auditor across skills, agents, plugins, MCP manifests, and scripts, returning Trust Score, grade, and findings as JSON.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "guide_workspace",
            "description": "Compute the 0-100 workspace health score across Hygiene, Wiring, Budget & Routing, Security, Eval Proof, and Utilization, plus prioritized next actions.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "budgetLimit": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Optional standing description token budget limit (must be > 0)."
                    },
                    "includeUsage": {
                        "type": "boolean",
                        "default": false,
                        "description": "Whether to scan local harness transcripts for Utilization scoring (default false)."
                    },
                    "staleDays": {
                        "type": "integer",
                        "minimum": 0,
                        "default": DEFAULT_STALE_DAYS,
                        "description": "Inactivity window in days when includeUsage is true (default 90)."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "recommend_workflow",
            "description": "Recommend ranked active skills and agents, matching plugin bundles, ambiguity warnings, and a multi-phase workflow for a task.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task": {
                        "type": "string",
                        "description": "Natural-language task prompt to match against the workspace catalogue."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_RECOMMEND_LIMIT,
                        "default": DEFAULT_RECOMMEND_LIMIT,
                        "description": "Maximum number of recommendations to return (1-20, default 5)."
                    }
                },
                "required": ["task"],
                "additionalProperties": false
            }
        },
        {
            "name": "resolve_skill",
            "description": "Resolve the highest-matching active skills and agents for a task query and return their full confined markdown bodies and recommended workflow on demand.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Natural-language task or capability query to resolve matching skills or agents."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_RESOLVE_LIMIT,
                        "default": DEFAULT_RESOLVE_LIMIT,
                        "description": "Maximum number of matches to return (1-10, default 3)."
                    },
                    "include_body": {
                        "type": "boolean",
                        "default": true,
                        "description": "Whether to include the full markdown body of each matched skill or agent (default true)."
                    }
                },
                "required": ["query"],
                "additionalProperties": false
            }
        }
    ])
}

fn ok_response(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn error_response(id: Value, code: i64, message: impl fmt::Display) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.to_string()
        }
    })
}

fn tool_ok(text: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }]
    })
}

fn tool_error(message: impl fmt::Display) -> Value {
    let raw = message.to_string();
    let text = if raw.starts_with("error:") {
        raw
    } else {
        format!("error: {raw}")
    };
    tool_raw_error(text)
}

fn tool_raw_error(text: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": true
    })
}
