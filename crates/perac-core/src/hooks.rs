use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::LazyLock;

use chrono::{SecondsFormat, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::guide;
use crate::harness::{self, HarnessKind};
use crate::link_state::{backup_path, is_link_or_junction, path_starts_with, same_normalized_path};
use crate::project;
use crate::{AssetType, Catalog, PeracError, Workspace};

const POLICY_VERSION: u32 = 1;
const POLICY_REL_PATH: &str = "policies/guardrails.toml";
const TELEMETRY_DIR_REL: &str = ".perac-telemetry";
const TELEMETRY_EVENTS_REL: &str = ".perac-telemetry/events.jsonl";
const PROMPT_CONFIDENCE_THRESHOLD: f64 = 0.35;
const PERAC_HOOK_MARKER: &str = "perac hook ";

const STANDARD_TARGET_KEYS: &[&str] = &[
    "command",
    "cmd",
    "CommandLine",
    "script",
    "path",
    "file_path",
    "url",
];

const FILE_EDIT_BODY_KEYS: &[&str] = &["content", "new_string", "old_string", "file_text", "edits"];

static SKILL_CALL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"Skill\(\s*([a-z0-9-]+)\s*\)").expect("skill call regex should compile")
});

/// Enforcement outcome for a declarative guardrail rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuardrailAction {
    Block,
    Warn,
    Allow,
}

impl GuardrailAction {
    /// Returns the canonical lowercase identifier for this action.
    pub fn as_str(self) -> &'static str {
        match self {
            GuardrailAction::Block => "block",
            GuardrailAction::Warn => "warn",
            GuardrailAction::Allow => "allow",
        }
    }
}

impl fmt::Display for GuardrailAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Output wire dialect used by `perac hook` subcommands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HookFormat {
    #[default]
    Auto,
    Claude,
    Gemini,
    Generic,
}

impl HookFormat {
    /// Returns the canonical lowercase identifier for this hook format.
    pub fn as_str(self) -> &'static str {
        match self {
            HookFormat::Auto => "auto",
            HookFormat::Claude => "claude",
            HookFormat::Gemini => "gemini",
            HookFormat::Generic => "generic",
        }
    }
}

impl fmt::Display for HookFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for HookFormat {
    type Err = PeracError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(HookFormat::Auto),
            "claude" => Ok(HookFormat::Claude),
            "gemini" => Ok(HookFormat::Gemini),
            "generic" => Ok(HookFormat::Generic),
            other => Err(PeracError::Validation(format!(
                "unknown hook format \"{other}\" — expected auto, claude, gemini, generic"
            ))),
        }
    }
}

/// Single deterministic guardrail rule inside `policies/guardrails.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardrailRule {
    pub id: String,
    #[serde(default)]
    pub tools: Vec<String>,
    pub pattern: String,
    #[serde(default)]
    pub fields: Vec<String>,
    pub action: GuardrailAction,
    pub reason: String,
}

/// Parsed guardrail policy file (`policies/guardrails.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardrailPolicy {
    pub version: u32,
    #[serde(default)]
    pub rules: Vec<GuardrailRule>,
}

/// Result returned by [`handle_pre_tool`], [`handle_prompt_submit`], and [`handle_post_tool`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookOutcome {
    pub exit_code: i32,
    pub stdout_json: serde_json::Value,
    pub stderr_message: Option<String>,
    pub decision: String,
    pub rule_id: Option<String>,
}

/// Compact runtime event appended to `<workspace>/.perac-telemetry/events.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryEvent {
    pub ts: String,
    pub harness: String,
    pub event: String,
    pub tool: Option<String>,
    pub asset: Option<String>,
    pub decision: Option<String>,
    pub rule_id: Option<String>,
}

/// Status or installation plan/result for one harness hook target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookInstallStatus {
    pub harness: HarnessKind,
    pub supported: bool,
    pub installed: bool,
    pub action: String,
    pub applied: bool,
    pub backup: Option<String>,
    pub note: Option<String>,
}

struct CompiledPolicy {
    rules: Vec<(GuardrailRule, Regex)>,
}

/// Loads and validates a TOML guardrail policy from `path`.
pub fn load_policy(path: &Path) -> Result<GuardrailPolicy, PeracError> {
    let meta = fs::symlink_metadata(path)?;
    if is_link_or_junction(path, &meta) {
        return Err(PeracError::PathConfinement(format!(
            "guardrail policy \"{}\" must not be a symlink or junction",
            path.display()
        )));
    }
    if !meta.is_file() {
        return Err(PeracError::Validation(format!(
            "guardrail policy \"{}\" must be a regular file",
            path.display()
        )));
    }

    let raw = fs::read_to_string(path)?;
    let policy: GuardrailPolicy = toml::from_str(&raw)?;
    validate_policy(&policy, path)?;
    Ok(policy)
}

fn validate_policy(policy: &GuardrailPolicy, path: &Path) -> Result<(), PeracError> {
    if policy.version != POLICY_VERSION {
        return Err(PeracError::Validation(format!(
            "{}: unsupported guardrail policy version {} — expected {POLICY_VERSION}",
            path.display(),
            policy.version
        )));
    }

    for (idx, rule) in policy.rules.iter().enumerate() {
        if rule.id.trim().is_empty() {
            return Err(PeracError::Validation(format!(
                "{}: rules[{idx}] must have a non-empty id",
                path.display()
            )));
        }
        if rule.pattern.is_empty() {
            return Err(PeracError::Validation(format!(
                "{}: rule \"{}\" must have a non-empty pattern",
                path.display(),
                rule.id
            )));
        }
        Regex::new(&rule.pattern).map_err(|err| {
            PeracError::Validation(format!(
                "{}: rule \"{}\" has invalid regex pattern ({err})",
                path.display(),
                rule.id
            ))
        })?;
    }
    Ok(())
}

fn compile_policy(policy: GuardrailPolicy) -> Result<CompiledPolicy, PeracError> {
    let mut rules = Vec::with_capacity(policy.rules.len());
    for rule in policy.rules {
        let regex = Regex::new(&rule.pattern).map_err(|err| {
            PeracError::Validation(format!(
                "rule \"{}\" has invalid regex pattern ({err})",
                rule.id
            ))
        })?;
        rules.push((rule, regex));
    }
    Ok(CompiledPolicy { rules })
}

/// Evaluates global and project-scoped guardrail rules against a pre-tool hook payload.
pub fn handle_pre_tool(
    ws: &Workspace,
    payload: &Value,
    format: HookFormat,
    cwd: Option<&Path>,
) -> Result<HookOutcome, PeracError> {
    let global_policy = load_global_policy(ws)?.map(compile_policy).transpose()?;
    let project_policy = load_project_policy(ws, payload, cwd)?
        .map(compile_policy)
        .transpose()?;

    let tool_name = extract_tool_name(payload);
    let tool_input = extract_tool_input(payload);

    let global_hit = global_policy
        .as_ref()
        .map(|pol| evaluate_compiled_policy(pol, tool_name.as_deref(), tool_input, payload))
        .transpose()?
        .flatten();

    // Global Block rules cannot be disabled or weakened by any project policy.
    let matched = if let Some(ref rule) = global_hit
        && rule.action == GuardrailAction::Block
    {
        Some(rule.clone())
    } else {
        let project_hit = project_policy
            .as_ref()
            .map(|pol| evaluate_compiled_policy(pol, tool_name.as_deref(), tool_input, payload))
            .transpose()?
            .flatten();
        project_hit.or(global_hit)
    };

    let Some(rule) = matched else {
        return Ok(HookOutcome {
            exit_code: 0,
            stdout_json: json!({ "decision": "allow" }),
            stderr_message: None,
            decision: "allow".to_string(),
            rule_id: None,
        });
    };

    let effective_format = resolve_output_format(format, payload);
    let harness = detect_harness(payload, effective_format);

    match rule.action {
        GuardrailAction::Block => {
            append_telemetry(
                ws,
                &TelemetryEvent {
                    ts: now_rfc3339(),
                    harness,
                    event: "pre-tool".to_string(),
                    tool: tool_name,
                    asset: None,
                    decision: Some("block".to_string()),
                    rule_id: Some(rule.id.clone()),
                },
            )?;

            let stdout_json = match effective_format {
                HookFormat::Gemini => json!({
                    "decision": "deny",
                    "rule_id": rule.id,
                    "reason": rule.reason,
                }),
                HookFormat::Auto | HookFormat::Claude | HookFormat::Generic => json!({
                    "decision": "block",
                    "rule_id": rule.id,
                    "reason": rule.reason,
                    "hookSpecificOutput": {
                        "hookEventName": "PreToolUse",
                        "permissionDecision": "deny",
                        "permissionDecisionReason": rule.reason,
                    }
                }),
            };

            Ok(HookOutcome {
                exit_code: 2,
                stdout_json,
                stderr_message: Some(format!("[PerAc guardrail:{}] {}", rule.id, rule.reason)),
                decision: "block".to_string(),
                rule_id: Some(rule.id),
            })
        }
        GuardrailAction::Warn => {
            append_telemetry(
                ws,
                &TelemetryEvent {
                    ts: now_rfc3339(),
                    harness,
                    event: "pre-tool".to_string(),
                    tool: tool_name,
                    asset: None,
                    decision: Some("warn".to_string()),
                    rule_id: Some(rule.id.clone()),
                },
            )?;

            Ok(HookOutcome {
                exit_code: 0,
                stdout_json: json!({
                    "decision": "warn",
                    "rule_id": rule.id,
                    "reason": rule.reason,
                }),
                stderr_message: None,
                decision: "warn".to_string(),
                rule_id: Some(rule.id),
            })
        }
        GuardrailAction::Allow => Ok(HookOutcome {
            exit_code: 0,
            stdout_json: json!({ "decision": "allow" }),
            stderr_message: None,
            decision: "allow".to_string(),
            rule_id: Some(rule.id),
        }),
    }
}

/// Recommends a matching workspace skill/agent as `additionalContext` on prompt submission.
pub fn handle_prompt_submit(
    ws: &Workspace,
    payload: &Value,
    _format: HookFormat,
) -> Result<HookOutcome, PeracError> {
    let prompt = ["prompt", "user_prompt", "message"]
        .iter()
        .find_map(|key| payload.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .unwrap_or("");

    if prompt.is_empty() {
        return Ok(HookOutcome {
            exit_code: 0,
            stdout_json: json!({}),
            stderr_message: None,
            decision: "allow".to_string(),
            rule_id: None,
        });
    }

    let guidance = guide::recommend_for_task(ws, prompt, 3);
    if let Some(top) = guidance.recommendations.first()
        && top.confidence >= PROMPT_CONFIDENCE_THRESHOLD
    {
        let hint = format!("PerAc suggested skill: {} — {}", top.path, top.description);
        return Ok(HookOutcome {
            exit_code: 0,
            stdout_json: json!({
                "additionalContext": hint,
                "hookSpecificOutput": {
                    "hookEventName": "UserPromptSubmit",
                    "additionalContext": hint,
                }
            }),
            stderr_message: None,
            decision: "allow".to_string(),
            rule_id: None,
        });
    }

    Ok(HookOutcome {
        exit_code: 0,
        stdout_json: json!({}),
        stderr_message: None,
        decision: "allow".to_string(),
        rule_id: None,
    })
}

/// Records compact post-tool usage/telemetry events to `<workspace>/.perac-telemetry/events.jsonl`.
pub fn handle_post_tool(ws: &Workspace, payload: &Value) -> Result<HookOutcome, PeracError> {
    let harness = detect_harness(payload, HookFormat::Auto);
    let tool = extract_tool_name(payload);
    let asset = extract_and_normalize_asset(ws, payload);

    append_telemetry(
        ws,
        &TelemetryEvent {
            ts: now_rfc3339(),
            harness,
            event: "post-tool".to_string(),
            tool,
            asset,
            decision: None,
            rule_id: None,
        },
    )?;

    Ok(HookOutcome {
        exit_code: 0,
        stdout_json: json!({ "recorded": true }),
        stderr_message: None,
        decision: "recorded".to_string(),
        rule_id: None,
    })
}

/// Installs or previews PerAc lifecycle hooks in supported harness `settings.json` configs.
///
/// Dry-run by default (`apply == false`). Preserves all existing user hooks and creates a
/// timestamped `.bak-*` backup before modifying an existing `settings.json`.
pub fn install_hooks(
    ws: &Workspace,
    targets: &[HarnessKind],
    base_overrides: &BTreeMap<HarnessKind, PathBuf>,
    apply: bool,
) -> Result<Vec<HookInstallStatus>, PeracError> {
    let selected = resolve_install_targets(targets, base_overrides);
    let workspace_suffix = build_workspace_cli_suffix(ws);

    let mut statuses = Vec::with_capacity(selected.len());
    for kind in selected {
        match hook_spec_for_harness(kind, &workspace_suffix) {
            None => statuses.push(unsupported_status(kind)),
            Some(specs) => {
                let base = resolve_harness_base(kind, base_overrides);
                let settings_path = base.join("settings.json");
                let status = apply_harness_hooks(kind, &settings_path, &specs, apply)?;
                statuses.push(status);
            }
        }
    }
    Ok(statuses)
}

/// Inspects current hook installation status across selected harnesses (read-only).
pub fn hooks_status(
    targets: &[HarnessKind],
    base_overrides: &BTreeMap<HarnessKind, PathBuf>,
) -> Vec<HookInstallStatus> {
    let selected = if targets.is_empty() {
        HarnessKind::ALL.to_vec()
    } else {
        dedup_targets(targets)
    };

    let mut statuses = Vec::with_capacity(selected.len());
    for kind in selected {
        let Some(specs) = hook_spec_for_harness(kind, "") else {
            statuses.push(unsupported_status(kind));
            continue;
        };
        let base = resolve_harness_base(kind, base_overrides);
        let settings_path = base.join("settings.json");
        statuses.push(inspect_harness_hooks(kind, &settings_path, &specs));
    }
    statuses
}

/// Reads the most recent `limit` telemetry events from `<workspace>/.perac-telemetry/events.jsonl`.
pub fn read_telemetry(ws: &Workspace, limit: usize) -> Vec<TelemetryEvent> {
    if limit == 0 {
        return Vec::new();
    }
    let Ok(path) = ws.confine(TELEMETRY_EVENTS_REL) else {
        return Vec::new();
    };
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return Vec::new();
    };
    if is_link_or_junction(&path, &meta) || !meta.is_file() {
        return Vec::new();
    }
    let Ok(file) = File::open(&path) else {
        return Vec::new();
    };

    let reader = BufReader::new(file);
    let mut events = Vec::new();
    for line_res in reader.lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(ev) = serde_json::from_str::<TelemetryEvent>(trimmed) {
            events.push(ev);
        }
    }

    if events.len() > limit {
        events.drain(..events.len() - limit);
    }
    events
}

fn load_global_policy(ws: &Workspace) -> Result<Option<GuardrailPolicy>, PeracError> {
    let path = ws.confine(POLICY_REL_PATH)?;
    match fs::symlink_metadata(&path) {
        Ok(_) => load_policy(&path).map(Some),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(PeracError::Io(err)),
    }
}

fn load_project_policy(
    ws: &Workspace,
    payload: &Value,
    cwd: Option<&Path>,
) -> Result<Option<GuardrailPolicy>, PeracError> {
    let effective_cwd = resolve_effective_cwd(payload, cwd);
    let Some((project_root, manifest)) = project::find_project_manifest(&effective_cwd) else {
        return Ok(None);
    };
    let Some(ref rel) = manifest.guardrails else {
        return Ok(None);
    };

    if let Some(project_path) = resolve_confined_project_file(&project_root, rel)? {
        return load_policy(&project_path).map(Some);
    }

    let ws_path = ws.confine(rel)?;
    match fs::symlink_metadata(&ws_path) {
        Ok(_) => load_policy(&ws_path).map(Some),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(PeracError::Io(err)),
    }
}

fn resolve_effective_cwd(payload: &Value, cwd: Option<&Path>) -> PathBuf {
    if let Some(explicit) = cwd
        && !explicit.as_os_str().is_empty()
    {
        return explicit.to_path_buf();
    }
    if let Some(raw) = payload
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return PathBuf::from(raw);
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn resolve_confined_project_file(
    project_root: &Path,
    rel: &str,
) -> Result<Option<PathBuf>, PeracError> {
    let trimmed = rel.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains('\0') {
        return Err(PeracError::PathConfinement(rel.to_string()));
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') || has_drive_prefix(trimmed) {
        return Err(PeracError::PathConfinement(rel.to_string()));
    }

    for comp in Path::new(trimmed).components() {
        if matches!(
            comp,
            Component::Prefix(_) | Component::RootDir | Component::ParentDir
        ) {
            return Err(PeracError::PathConfinement(rel.to_string()));
        }
    }

    let mut parts = Vec::new();
    for seg in trimmed.split(['/', '\\']) {
        if seg == ".." {
            return Err(PeracError::PathConfinement(rel.to_string()));
        }
        if seg.is_empty() || seg == "." {
            continue;
        }
        parts.push(seg);
    }
    if parts.is_empty() {
        return Err(PeracError::PathConfinement(rel.to_string()));
    }

    let canon_root = fs::canonicalize(project_root).unwrap_or_else(|_| project_root.to_path_buf());
    let mut cur = project_root.to_path_buf();

    for (idx, part) in parts.iter().enumerate() {
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_link_or_junction(&cur, &meta) {
                    return Err(PeracError::PathConfinement(rel.to_string()));
                }
                if let Ok(canon_cur) = fs::canonicalize(&cur)
                    && !path_starts_with(&canon_cur, &canon_root)
                {
                    return Err(PeracError::PathConfinement(rel.to_string()));
                }
                if idx + 1 == parts.len() {
                    if !meta.is_file() {
                        return Err(PeracError::Validation(format!(
                            "project guardrail policy \"{}\" must be a regular file",
                            cur.display()
                        )));
                    }
                    return Ok(Some(cur));
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(PeracError::Io(err)),
        }
    }

    Ok(None)
}

fn has_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn evaluate_compiled_policy(
    policy: &CompiledPolicy,
    tool_name: Option<&str>,
    tool_input: Option<&Value>,
    payload: &Value,
) -> Result<Option<GuardrailRule>, PeracError> {
    for (rule, regex) in &policy.rules {
        if !tool_matches(&rule.tools, tool_name) {
            continue;
        }
        let candidates = extract_candidate_strings(rule, tool_input, payload)?;
        if candidates.iter().any(|text| regex.is_match(text)) {
            return Ok(Some(rule.clone()));
        }
    }
    Ok(None)
}

fn tool_matches(rule_tools: &[String], tool_name: Option<&str>) -> bool {
    if rule_tools.is_empty() {
        return true;
    }
    rule_tools
        .iter()
        .any(|t| t == "*" || tool_name.is_some_and(|actual| t.eq_ignore_ascii_case(actual)))
}

fn extract_tool_name(payload: &Value) -> Option<String> {
    payload
        .get("tool_name")
        .or_else(|| payload.get("tool"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn extract_tool_input(payload: &Value) -> Option<&Value> {
    payload
        .get("tool_input")
        .or_else(|| payload.get("input"))
        .filter(|v| !v.is_null())
}

fn extract_candidate_strings(
    rule: &GuardrailRule,
    tool_input: Option<&Value>,
    payload: &Value,
) -> Result<Vec<String>, PeracError> {
    let mut out = Vec::new();
    match tool_input {
        Some(Value::String(s)) => {
            out.push(s.clone());
        }
        Some(Value::Object(map)) => {
            if !rule.fields.is_empty() {
                for key in &rule.fields {
                    if let Some(val) = map.get(key) {
                        push_value_strings(val, &mut out);
                    }
                }
            } else {
                let mut has_known_key = false;
                for &key in STANDARD_TARGET_KEYS {
                    if let Some(val) = map.get(key) {
                        has_known_key = true;
                        push_value_strings(val, &mut out);
                    }
                }
                let is_file_edit_obj = FILE_EDIT_BODY_KEYS.iter().any(|k| map.contains_key(*k));
                if !has_known_key && !is_file_edit_obj {
                    out.push(serde_json::to_string(map)?);
                }
            }
        }
        Some(other) => {
            if rule.fields.is_empty() {
                out.push(serde_json::to_string(other)?);
            }
        }
        None => {
            if let Some(map) = payload.as_object() {
                let keys: Vec<&str> = if rule.fields.is_empty() {
                    STANDARD_TARGET_KEYS.to_vec()
                } else {
                    rule.fields.iter().map(String::as_str).collect()
                };
                for key in keys {
                    if let Some(val) = map.get(key) {
                        push_value_strings(val, &mut out);
                    }
                }
            }
        }
    }
    Ok(out)
}

fn push_value_strings(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::Null => {}
        Value::String(s) => out.push(s.clone()),
        Value::Array(items) => {
            for item in items {
                push_value_strings(item, out);
            }
        }
        other => out.push(other.to_string()),
    }
}

fn resolve_output_format(format: HookFormat, payload: &Value) -> HookFormat {
    if format != HookFormat::Auto {
        return format;
    }
    if matches!(
        payload.get("hook_event_name").and_then(Value::as_str),
        Some("BeforeTool" | "BeforeAgent" | "AfterTool")
    ) {
        HookFormat::Gemini
    } else {
        HookFormat::Claude
    }
}

fn detect_harness(payload: &Value, format: HookFormat) -> String {
    if let Some(raw) = payload
        .get("harness")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return raw.to_ascii_lowercase();
    }
    match format {
        HookFormat::Claude => "claude".to_string(),
        HookFormat::Gemini => "gemini".to_string(),
        HookFormat::Auto | HookFormat::Generic => {
            match payload.get("hook_event_name").and_then(Value::as_str) {
                Some("PreToolUse" | "UserPromptSubmit" | "PostToolUse") => "claude".to_string(),
                Some("BeforeTool" | "BeforeAgent" | "AfterTool") => "gemini".to_string(),
                _ => "unknown".to_string(),
            }
        }
    }
}

fn extract_and_normalize_asset(ws: &Workspace, payload: &Value) -> Option<String> {
    if let Some(raw_asset) = payload.get("asset").and_then(Value::as_str)
        && let Some(norm) = normalize_catalog_asset(ws, raw_asset)
    {
        return Some(norm);
    }

    let input = extract_tool_input(payload);
    if let Some(Value::Object(map)) = input {
        if let Some(raw_skill) = map.get("skill").and_then(Value::as_str)
            && let Some(norm) = normalize_typed_asset(ws, AssetType::Skill, raw_skill)
        {
            return Some(norm);
        }
        for key in ["subagent_type", "agent"] {
            if let Some(raw_agent) = map.get(key).and_then(Value::as_str)
                && let Some(norm) = normalize_typed_asset(ws, AssetType::Agent, raw_agent)
            {
                return Some(norm);
            }
        }
        if let Some(raw_asset) = map.get("asset").and_then(Value::as_str)
            && let Some(norm) = normalize_catalog_asset(ws, raw_asset)
        {
            return Some(norm);
        }
        for val in map.values() {
            if let Some(norm) = find_skill_call_in_value(ws, val) {
                return Some(norm);
            }
        }
    } else if let Some(val) = input {
        if let Some(norm) = find_skill_call_in_value(ws, val) {
            return Some(norm);
        }
        if let Some(raw) = val.as_str()
            && let Some(norm) = normalize_catalog_asset(ws, raw)
        {
            return Some(norm);
        }
    }

    None
}

fn normalize_catalog_asset(ws: &Workspace, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(cap) = SKILL_CALL_RE.captures(trimmed)
        && let Some(name) = cap.get(1).map(|m| m.as_str())
    {
        return normalize_typed_asset(ws, AssetType::Skill, name);
    }
    if let Some(skill_name) = trimmed.strip_prefix("skills/") {
        return normalize_typed_asset(ws, AssetType::Skill, skill_name);
    }
    if let Some(agent_name) = trimmed.strip_prefix("agents/") {
        return normalize_typed_asset(ws, AssetType::Agent, agent_name);
    }
    normalize_typed_asset(ws, AssetType::Skill, trimmed)
        .or_else(|| normalize_typed_asset(ws, AssetType::Agent, trimmed))
}

fn normalize_typed_asset(ws: &Workspace, asset_type: AssetType, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(cap) = SKILL_CALL_RE.captures(trimmed)
        && asset_type == AssetType::Skill
        && let Some(name) = cap.get(1).map(|m| m.as_str())
        && Catalog::exists(ws, AssetType::Skill, name)
    {
        return Some(format!("skills/{name}"));
    }

    let candidate = match asset_type {
        AssetType::Skill => trimmed.strip_prefix("skills/").unwrap_or(trimmed),
        AssetType::Agent => {
            let no_prefix = trimmed.strip_prefix("agents/").unwrap_or(trimmed);
            no_prefix.strip_suffix(".md").unwrap_or(no_prefix)
        }
        AssetType::Mcp | AssetType::Plugin => return None,
    };

    if Catalog::exists(ws, asset_type, candidate) {
        Some(format!("{}/{candidate}", asset_type.dir_name()))
    } else {
        None
    }
}

fn find_skill_call_in_value(ws: &Workspace, val: &Value) -> Option<String> {
    match val {
        Value::String(s) => {
            for cap in SKILL_CALL_RE.captures_iter(s) {
                if let Some(name) = cap.get(1).map(|m| m.as_str())
                    && Catalog::exists(ws, AssetType::Skill, name)
                {
                    return Some(format!("skills/{name}"));
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(|v| find_skill_call_in_value(ws, v)),
        Value::Object(map) => map.values().find_map(|v| find_skill_call_in_value(ws, v)),
        _ => None,
    }
}

fn append_telemetry(ws: &Workspace, event: &TelemetryEvent) -> Result<(), PeracError> {
    let dir = ws.confine(TELEMETRY_DIR_REL)?;
    if let Ok(meta) = fs::symlink_metadata(&dir) {
        if is_link_or_junction(&dir, &meta) || !meta.is_dir() {
            return Err(PeracError::PathConfinement(TELEMETRY_DIR_REL.to_string()));
        }
    } else {
        fs::create_dir_all(&dir)?;
    }

    let path = ws.confine(TELEMETRY_EVENTS_REL)?;
    if let Ok(meta) = fs::symlink_metadata(&path)
        && (is_link_or_junction(&path, &meta) || !meta.is_file())
    {
        return Err(PeracError::PathConfinement(
            TELEMETRY_EVENTS_REL.to_string(),
        ));
    }

    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    let line = serde_json::to_string(event)?;
    writeln!(file, "{line}")?;
    file.flush()?;
    Ok(())
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

struct HookEventSpec {
    event_key: &'static str,
    subcommand: &'static str,
    format_flag: &'static str,
    matcher: Option<&'static str>,
    command: String,
}

fn hook_spec_for_harness(kind: HarnessKind, workspace_suffix: &str) -> Option<Vec<HookEventSpec>> {
    match kind {
        HarnessKind::Claude => Some(vec![
            HookEventSpec {
                event_key: "PreToolUse",
                subcommand: "pre-tool",
                format_flag: "--format claude",
                matcher: Some(".*"),
                command: format!("perac hook pre-tool --format claude{workspace_suffix}"),
            },
            HookEventSpec {
                event_key: "UserPromptSubmit",
                subcommand: "prompt-submit",
                format_flag: "--format claude",
                matcher: None,
                command: format!("perac hook prompt-submit --format claude{workspace_suffix}"),
            },
            HookEventSpec {
                event_key: "PostToolUse",
                subcommand: "post-tool",
                format_flag: "--format claude",
                matcher: Some(".*"),
                command: format!("perac hook post-tool --format claude{workspace_suffix}"),
            },
        ]),
        HarnessKind::Gemini => Some(vec![
            HookEventSpec {
                event_key: "BeforeTool",
                subcommand: "pre-tool",
                format_flag: "--format gemini",
                matcher: Some(".*"),
                command: format!("perac hook pre-tool --format gemini{workspace_suffix}"),
            },
            HookEventSpec {
                event_key: "BeforeAgent",
                subcommand: "prompt-submit",
                format_flag: "--format gemini",
                matcher: Some(".*"),
                command: format!("perac hook prompt-submit --format gemini{workspace_suffix}"),
            },
            HookEventSpec {
                event_key: "AfterTool",
                subcommand: "post-tool",
                format_flag: "--format gemini",
                matcher: Some(".*"),
                command: format!("perac hook post-tool --format gemini{workspace_suffix}"),
            },
        ]),
        HarnessKind::Codex
        | HarnessKind::Cursor
        | HarnessKind::OpenCode
        | HarnessKind::Windsurf
        | HarnessKind::Cline
        | HarnessKind::Copilot => None,
    }
}

fn unsupported_status(kind: HarnessKind) -> HookInstallStatus {
    HookInstallStatus {
        harness: kind,
        supported: false,
        installed: false,
        action: "unsupported".to_string(),
        applied: false,
        backup: None,
        note: Some(format!(
            "{kind} does not expose a standardized settings.json hook registry yet"
        )),
    }
}

fn resolve_harness_base(
    kind: HarnessKind,
    base_overrides: &BTreeMap<HarnessKind, PathBuf>,
) -> PathBuf {
    base_overrides
        .get(&kind)
        .cloned()
        .unwrap_or_else(|| harness::adapter(kind).default_root())
}

fn dedup_targets(targets: &[HarnessKind]) -> Vec<HarnessKind> {
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::with_capacity(targets.len());
    for &t in targets {
        if seen.insert(t) {
            ordered.push(t);
        }
    }
    ordered
}

fn resolve_install_targets(
    targets: &[HarnessKind],
    base_overrides: &BTreeMap<HarnessKind, PathBuf>,
) -> Vec<HarnessKind> {
    if !targets.is_empty() {
        return dedup_targets(targets);
    }

    let supported = [HarnessKind::Claude, HarnessKind::Gemini];
    let detected: Vec<HarnessKind> = supported
        .iter()
        .copied()
        .filter(|&kind| {
            base_overrides.contains_key(&kind) || harness::adapter(kind).default_root().exists()
        })
        .collect();

    if detected.is_empty() {
        supported.to_vec()
    } else {
        detected
    }
}

fn build_workspace_cli_suffix(ws: &Workspace) -> String {
    let default_ws = Workspace::resolve_default(None);
    if same_normalized_path(ws.root(), &default_ws) {
        return String::new();
    }
    let normalized = ws.root().to_string_lossy().replace('\\', "/");
    let safe_unquoted = !normalized.is_empty()
        && normalized
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | ':'));
    if safe_unquoted {
        format!(" --workspace {normalized}")
    } else {
        let escaped = normalized.replace('"', "\\\"");
        format!(" --workspace \"{escaped}\"")
    }
}

fn inspect_harness_hooks(
    kind: HarnessKind,
    settings_path: &Path,
    specs: &[HookEventSpec],
) -> HookInstallStatus {
    match fs::symlink_metadata(settings_path) {
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return HookInstallStatus {
                harness: kind,
                supported: true,
                installed: false,
                action: "not installed".to_string(),
                applied: false,
                backup: None,
                note: None,
            };
        }
        Err(err) => {
            return HookInstallStatus {
                harness: kind,
                supported: true,
                installed: false,
                action: "invalid config".to_string(),
                applied: false,
                backup: None,
                note: Some(err.to_string()),
            };
        }
        Ok(meta) => {
            if is_link_or_junction(settings_path, &meta) || !meta.is_file() {
                return HookInstallStatus {
                    harness: kind,
                    supported: true,
                    installed: false,
                    action: "invalid config".to_string(),
                    applied: false,
                    backup: None,
                    note: Some("settings.json is not a regular file".to_string()),
                };
            }
        }
    }

    let raw = match fs::read_to_string(settings_path) {
        Ok(s) => s,
        Err(err) => {
            return HookInstallStatus {
                harness: kind,
                supported: true,
                installed: false,
                action: "invalid config".to_string(),
                applied: false,
                backup: None,
                note: Some(err.to_string()),
            };
        }
    };
    let root: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(err) => {
            return HookInstallStatus {
                harness: kind,
                supported: true,
                installed: false,
                action: "invalid config".to_string(),
                applied: false,
                backup: None,
                note: Some(err.to_string()),
            };
        }
    };

    let Some(root_obj) = root.as_object() else {
        return HookInstallStatus {
            harness: kind,
            supported: true,
            installed: false,
            action: "invalid config".to_string(),
            applied: false,
            backup: None,
            note: Some("settings.json root must be a JSON object".to_string()),
        };
    };

    let Some(hooks_obj) = root_obj.get("hooks").and_then(Value::as_object) else {
        return HookInstallStatus {
            harness: kind,
            supported: true,
            installed: false,
            action: "not installed".to_string(),
            applied: false,
            backup: None,
            note: None,
        };
    };

    let mut present_count = 0usize;
    let mut valid_count = 0usize;
    for spec in specs {
        let Some(entries) = hooks_obj.get(spec.event_key).and_then(Value::as_array) else {
            continue;
        };
        let cmds = collect_perac_commands(entries);
        if !cmds.is_empty() {
            present_count += 1;
            if cmds
                .iter()
                .any(|c| c.contains(spec.subcommand) && c.contains(spec.format_flag))
            {
                valid_count += 1;
            }
        }
    }

    if valid_count == specs.len() {
        HookInstallStatus {
            harness: kind,
            supported: true,
            installed: true,
            action: "installed".to_string(),
            applied: false,
            backup: None,
            note: None,
        }
    } else if present_count > 0 {
        HookInstallStatus {
            harness: kind,
            supported: true,
            installed: false,
            action: "partial".to_string(),
            applied: false,
            backup: None,
            note: Some("missing or outdated PerAc hook entries".to_string()),
        }
    } else {
        HookInstallStatus {
            harness: kind,
            supported: true,
            installed: false,
            action: "not installed".to_string(),
            applied: false,
            backup: None,
            note: None,
        }
    }
}

fn collect_perac_commands(groups: &[Value]) -> Vec<&str> {
    let mut out = Vec::new();
    for group in groups {
        if let Some(cmd) = group.get("command").and_then(Value::as_str)
            && cmd.contains(PERAC_HOOK_MARKER)
        {
            out.push(cmd);
        }
        if let Some(inner) = group.get("hooks").and_then(Value::as_array) {
            for item in inner {
                if let Some(cmd) = item.get("command").and_then(Value::as_str)
                    && cmd.contains(PERAC_HOOK_MARKER)
                {
                    out.push(cmd);
                }
            }
        }
    }
    out
}

fn apply_harness_hooks(
    kind: HarnessKind,
    settings_path: &Path,
    specs: &[HookEventSpec],
    apply: bool,
) -> Result<HookInstallStatus, PeracError> {
    let existed_file = match fs::symlink_metadata(settings_path) {
        Ok(meta) => {
            if is_link_or_junction(settings_path, &meta) {
                return Err(PeracError::PathConfinement(format!(
                    "{} must not be a symlink or junction",
                    settings_path.display()
                )));
            }
            if !meta.is_file() {
                return Err(PeracError::Validation(format!(
                    "{} must be a regular file",
                    settings_path.display()
                )));
            }
            true
        }
        Err(err) if err.kind() == ErrorKind::NotFound => false,
        Err(err) => return Err(PeracError::Io(err)),
    };

    let original_root: Value = if existed_file {
        let raw = fs::read_to_string(settings_path)?;
        serde_json::from_str(&raw)?
    } else {
        json!({})
    };

    let mut root = original_root.clone();
    let root_obj = root.as_object_mut().ok_or_else(|| {
        PeracError::Validation(format!(
            "{} must contain a JSON object",
            settings_path.display()
        ))
    })?;

    let hooks_val = root_obj.entry("hooks").or_insert_with(|| json!({}));
    let hooks_obj = hooks_val.as_object_mut().ok_or_else(|| {
        PeracError::Validation(format!(
            "{}: \"hooks\" must be a JSON object",
            settings_path.display()
        ))
    })?;

    let mut had_any_perac_hook = false;
    let mut had_all_exact = existed_file;

    for spec in specs {
        let arr_val = hooks_obj.entry(spec.event_key).or_insert_with(|| json!([]));
        let arr = arr_val.as_array_mut().ok_or_else(|| {
            PeracError::Validation(format!(
                "{}: \"hooks.{}\" must be a JSON array",
                settings_path.display(),
                spec.event_key
            ))
        })?;

        let (existed_in_event, matched_exact) = merge_event_hook_array(arr, spec);
        if existed_in_event {
            had_any_perac_hook = true;
        }
        if !matched_exact {
            had_all_exact = false;
        }
    }

    if existed_file && root == original_root {
        return Ok(HookInstallStatus {
            harness: kind,
            supported: true,
            installed: true,
            action: "unchanged".to_string(),
            applied: false,
            backup: None,
            note: None,
        });
    }

    if !apply {
        let action = if had_any_perac_hook {
            "would update"
        } else {
            "would install"
        };
        return Ok(HookInstallStatus {
            harness: kind,
            supported: true,
            installed: had_all_exact,
            action: action.to_string(),
            applied: false,
            backup: None,
            note: None,
        });
    }

    let backup = if existed_file {
        let bak = backup_path(settings_path);
        fs::copy(settings_path, &bak)?;
        bak.file_name()
            .map(|name| name.to_string_lossy().into_owned())
    } else {
        if let Some(parent) = settings_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        None
    };

    let mut rendered = serde_json::to_string_pretty(&root)?;
    rendered.push('\n');
    fs::write(settings_path, rendered.as_bytes())?;

    Ok(HookInstallStatus {
        harness: kind,
        supported: true,
        installed: true,
        action: if had_any_perac_hook {
            "updated".to_string()
        } else {
            "installed".to_string()
        },
        applied: true,
        backup,
        note: None,
    })
}

fn merge_event_hook_array(arr: &mut Vec<Value>, spec: &HookEventSpec) -> (bool, bool) {
    let mut found_first = false;
    let mut matched_exact = false;

    let mut updated_arr = Vec::with_capacity(arr.len() + 1);

    for mut group in arr.drain(..) {
        let is_flat_perac = group
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(|cmd| cmd.contains(PERAC_HOOK_MARKER));

        if is_flat_perac {
            if !found_first {
                found_first = true;
                matched_exact =
                    group.get("command").and_then(Value::as_str) == Some(spec.command.as_str());
                updated_arr.push(build_hook_group(spec));
            }
            continue;
        }

        if let Some(group_obj) = group.as_object_mut()
            && let Some(inner_arr) = group_obj.get_mut("hooks").and_then(Value::as_array_mut)
        {
            let mut kept_inner = Vec::with_capacity(inner_arr.len());
            for mut item in inner_arr.drain(..) {
                let is_perac = item
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|cmd| cmd.contains(PERAC_HOOK_MARKER));
                if is_perac {
                    if !found_first {
                        found_first = true;
                        let item_cmd = item.get("command").and_then(Value::as_str);
                        let item_type = item.get("type").and_then(Value::as_str);
                        if item_cmd == Some(spec.command.as_str()) && item_type == Some("command") {
                            matched_exact = true;
                        } else if let Some(item_obj) = item.as_object_mut() {
                            item_obj
                                .insert("type".to_string(), Value::String("command".to_string()));
                            item_obj
                                .insert("command".to_string(), Value::String(spec.command.clone()));
                        }
                        kept_inner.push(item);
                    }
                } else {
                    kept_inner.push(item);
                }
            }
            *inner_arr = kept_inner;
            if !inner_arr.is_empty() {
                updated_arr.push(group);
            }
            continue;
        }

        updated_arr.push(group);
    }

    if !found_first {
        updated_arr.push(build_hook_group(spec));
    }

    *arr = updated_arr;
    (found_first, matched_exact)
}

fn build_hook_group(spec: &HookEventSpec) -> Value {
    let mut group = Map::new();
    if let Some(matcher) = spec.matcher {
        group.insert("matcher".to_string(), Value::String(matcher.to_string()));
    }
    group.insert(
        "hooks".to_string(),
        json!([
            {
                "type": "command",
                "command": spec.command,
            }
        ]),
    );
    Value::Object(group)
}
