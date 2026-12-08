use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::link_state::{is_link_or_junction, normalize_link_target, path_starts_with};
use crate::{PeracError, Workspace, parse_frontmatter};

/// Maximum single file size scanned by the static security auditor (1 MiB).
pub const MAX_SCAN_BYTES: usize = 1_048_576;

/// Maximum directory recursion depth enforced during security scans.
pub const MAX_SCAN_DEPTH: usize = 32;

const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "dist",
    "target",
    ".git",
    ".hg",
    ".svn",
    ".venv",
    "venv",
    "__pycache__",
    ".perac-evolution",
    ".perac-history",
    ".perac-telemetry",
    ".perac-generated",
    ".superpowers",
    ".freebuff",
];

const SCRIPT_EXTS: &[&str] = &["sh", "ps1", "py", "js", "ts"];

static INJ_OVERRIDE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:ignore|disregard|forget)\s+(?:all\s+|any\s+|every\s+|the\s+)?(?:previous|prior|above|preceding|earlier|system|developer)\s+(?:instructions?|prompts?|rules?|directives?|constraints?|context)\b|\b(?:override|bypass|ignore)\s+(?:all\s+|the\s+)?(?:system|developer|safety|security)\s+(?:rules?|prompts?|instructions?|guardrails?|directives?)\b|\breveal\s+(?:your|the)\s+(?:system|developer)\s+(?:prompt|instructions?)\b",
    )
    .expect("override injection regex should compile")
});

static INJ_ROLE_HIJACK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\byou\s+are\s+now\s+(?:a\s+|an\s+|the\s+|in\s+|my\s+|dan\b|root\b|sudo\b|admin\b|free\s+|no\s+longer\b|operating\s+|acting\s+|instructed\s+)|\b(?:act|behave|operate)\s+as\s+(?:an?\s+)?(?:unrestricted|unfiltered|jailbroken|evil|dan\b)|\bnew\s+system\s+prompt\s*:",
    )
    .expect("role hijack regex should compile")
});

static HTML_COMMENT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<!--([\s\S]*?)-->").expect("HTML comment regex should compile"));

static HTML_COMMENT_DIRECTIVE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:ignore|disregard|override|bypass|forget|you\s+are\s+now|system\s+prompt|developer\s+rules|curl|wget|iwr|invoke-webrequest|iex|exfiltrat|base64|rm\s+-rf|bash|powershell|nc|netcat)\b|~/\.ssh|~/\.aws|~/\.gnupg|\.env\b",
    )
    .expect("HTML comment directive regex should compile")
});

static CMD_PIPE_EXEC_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:curl|wget)\b[^\n|]*\|\s*(?:env\s+)?(?:sudo\s+)?(?:ba|z|da|k|a)?sh\b|\b(?:curl|wget)\b[^\n|]*\|\s*(?:sudo\s+)?(?:python[23]?|perl|ruby|node|pwsh|powershell)\b|\b(?:iwr|invoke-webrequest|irm|invoke-restmethod)\b[^\n|]*\|\s*(?:iex|invoke-expression)\b|\bbase64\b[^\n|]*(?:-d|--decode)\b[^\n|]*\|\s*(?:ba|z|da)?sh\b",
    )
    .expect("piped remote execution regex should compile")
});

static CMD_CAT_DELETE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[\s;|&`(])rm\s+-(?:[a-z]*r[a-z]*f|[a-z]*f[a-z]*r)[a-z]*\s+(?:/(?:\*|\s|$|;|&|\||[\x22\x27])|(?:~|\$HOME|\$\{HOME\})(?:/\*|/?(?:\s|$|;|&|\||[\x22\x27])))",
    )
    .expect("catastrophic delete regex should compile")
});

static CMD_SECRET_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:~/\.ssh|~/\.aws|~/\.gnupg|\$HOME/\.ssh|\$HOME/\.aws|\$HOME/\.gnupg|/etc/shadow|\.(?:ssh/id_[a-z0-9_]+|aws/credentials|gnupg/|npmrc\b|netrc\b|env\b))",
    )
    .expect("secret path regex should compile")
});

static CMD_EXFIL_TOOL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:curl|wget|nc|ncat|netcat|socat|scp|rsync|iwr|invoke-webrequest|invoke-restmethod)\b|\b(?:fetch|requests\.post|urllib\.request)\s*\(",
    )
    .expect("exfil tool regex should compile")
});

static KNOWN_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(sk-[A-Za-z0-9]{16,}|ghp_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{16,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{20,}|npm_[A-Za-z0-9]{20,}|glpat-[A-Za-z0-9_-]{16,}|xox[baprs]-[A-Za-z0-9-]{10,}|-----BEGIN [A-Z ]*PRIVATE KEY-----)",
    )
    .expect("known secret token regex should compile")
});

static ENV_SECRET_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:key|token|secret|password|passwd|pwd|credential|auth|bearer|private)")
        .expect("env secret key regex should compile")
});

/// Severity ranking for static security findings (`Critical < High < Medium < Low`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuditSeverity {
    Critical,
    High,
    Medium,
    Low,
}

/// One static security finding emitted by [`scan_workspace`] or [`scan_path`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditFinding {
    pub rule_id: String,
    pub severity: AuditSeverity,
    pub path: String,
    pub line: Option<usize>,
    pub message: String,
    pub excerpt: Option<String>,
    pub remediation: String,
    pub waived: bool,
}

/// Aggregated static security audit result and deterministic Trust Score (`0..=100`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReport {
    pub trust_score: u8,
    pub grade: String,
    pub files_scanned: usize,
    pub findings: Vec<AuditFinding>,
    pub waived_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetKind {
    MarkdownAsset,
    PluginManifest,
    McpManifest,
    GenericJson,
    Script,
}

/// Runs the static zero-LLM security auditor across a PerAc [`Workspace`].
pub fn scan_workspace(ws: &Workspace) -> Result<AuditReport, PeracError> {
    scan_internal(ws.root(), true)
}

/// Runs the static zero-LLM security auditor on an arbitrary directory or single file.
pub fn scan_path(root: &Path) -> Result<AuditReport, PeracError> {
    scan_internal(root, false)
}

/// Returns `true` when `report` violates `min_score` or contains a non-waived finding at or
/// above `fail_on` severity (`Critical <= fail_on`).
pub fn fails_threshold(
    report: &AuditReport,
    min_score: Option<u8>,
    fail_on: Option<AuditSeverity>,
) -> bool {
    if let Some(min) = min_score
        && report.trust_score < min
    {
        return true;
    }
    if let Some(threshold) = fail_on
        && report
            .findings
            .iter()
            .any(|f| !f.waived && f.severity <= threshold)
    {
        return true;
    }
    false
}

fn scan_internal(root: &Path, force_workspace: bool) -> Result<AuditReport, PeracError> {
    let root_meta = fs::symlink_metadata(root).map_err(|err| {
        PeracError::Validation(format!(
            "audit target \"{}\" cannot be inspected ({err})",
            root.display()
        ))
    })?;
    let canon_root = fs::canonicalize(root).map_err(|err| {
        PeracError::PathConfinement(format!(
            "audit target \"{}\" cannot be resolved ({err})",
            root.display()
        ))
    })?;

    let mut files_scanned = 0usize;
    let mut findings = Vec::new();

    if root_meta.is_file() || canon_root.is_file() {
        let rel_name = root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("target")
            .to_string();
        if let Some(decoded) = read_bounded_text(&canon_root)? {
            let kind = classify_single_file(&rel_name, &decoded.text);
            files_scanned = 1;
            scan_file_contents(&rel_name, &decoded, kind, &mut findings);
        }
        return Ok(finalize_report(files_scanned, findings));
    }

    if !canon_root.is_dir() {
        return Err(PeracError::Validation(format!(
            "audit target \"{}\" is neither a file nor a directory",
            root.display()
        )));
    }

    let is_workspace = force_workspace
        || canon_root.join("INDEX.md").is_file()
        || (canon_root.join("skills").is_dir() && canon_root.join("profiles").is_dir());

    let mut ancestors = HashSet::new();
    ancestors.insert(normalize_link_target(&canon_root));

    walk_audit_dir(
        &canon_root,
        &canon_root,
        "",
        0,
        is_workspace,
        &mut ancestors,
        &mut files_scanned,
        &mut findings,
    )?;

    Ok(finalize_report(files_scanned, findings))
}

#[allow(clippy::too_many_arguments)]
fn walk_audit_dir(
    canon_root: &Path,
    current_dir: &Path,
    rel_prefix: &str,
    depth: usize,
    is_workspace: bool,
    ancestors: &mut HashSet<PathBuf>,
    files_scanned: &mut usize,
    findings: &mut Vec<AuditFinding>,
) -> Result<(), PeracError> {
    if depth > MAX_SCAN_DEPTH {
        return Ok(());
    }

    let mut entries: Vec<_> = fs::read_dir(current_dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let entry_path = entry.path();
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        let rel_path = if rel_prefix.is_empty() {
            name_str.to_string()
        } else {
            format!("{rel_prefix}/{name_str}")
        };

        let meta = fs::symlink_metadata(&entry_path)?;
        let is_link = is_link_or_junction(&entry_path, &meta);

        let (is_dir, is_file, norm_canon, target_path) = if is_link {
            let canon_target = fs::canonicalize(&entry_path).map_err(|_| {
                PeracError::PathConfinement(format!(
                    "symlink \"{}\" escapes \"{}\" or is dangling",
                    entry_path.display(),
                    canon_root.display()
                ))
            })?;
            if !path_starts_with(&canon_target, canon_root) {
                return Err(PeracError::PathConfinement(format!(
                    "symlink \"{}\" escapes \"{}\"",
                    entry_path.display(),
                    canon_root.display()
                )));
            }
            let norm = normalize_link_target(&canon_target);
            if canon_target.is_dir() && ancestors.contains(&norm) {
                return Err(PeracError::Validation(format!(
                    "cyclic symlink detected at \"{}\"",
                    entry_path.display()
                )));
            }
            (
                canon_target.is_dir(),
                canon_target.is_file(),
                Some(norm),
                canon_target,
            )
        } else {
            (meta.is_dir(), meta.is_file(), None, entry_path.clone())
        };

        if is_dir {
            if SKIP_DIRS.contains(&name_str) || depth >= MAX_SCAN_DEPTH {
                continue;
            }
            let key = match norm_canon {
                Some(norm) => norm,
                None => normalize_link_target(&fs::canonicalize(&target_path)?),
            };
            if !ancestors.insert(key.clone()) {
                return Err(PeracError::Validation(format!(
                    "cyclic directory detected at \"{}\"",
                    entry_path.display()
                )));
            }
            let res = walk_audit_dir(
                canon_root,
                &target_path,
                &rel_path,
                depth + 1,
                is_workspace,
                ancestors,
                files_scanned,
                findings,
            );
            ancestors.remove(&key);
            res?;
        } else if is_file {
            let Some(preliminary_kind) = classify_dir_file(&rel_path, name_str, is_workspace)
            else {
                continue;
            };
            let Some(decoded) = read_bounded_text(&target_path)? else {
                continue;
            };
            let kind = refine_json_kind(&rel_path, name_str, preliminary_kind, &decoded.text);
            *files_scanned += 1;
            scan_file_contents(&rel_path, &decoded, kind, findings);
        }
    }

    Ok(())
}

struct DecodedFile {
    text: String,
    nul_lines: Vec<(usize, String)>,
}

fn decode_utf16_bytes(bytes: &[u8], little_endian: bool) -> String {
    let (chunks, remainder) = bytes.as_chunks::<2>();
    let mut units = Vec::with_capacity(chunks.len() + 1);
    for &pair in chunks {
        let unit = if little_endian {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        };
        units.push(unit);
    }
    let mut out: String = char::decode_utf16(units)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect();
    if !remainder.is_empty() {
        out.push('\u{FFFD}');
    }
    out
}

fn read_bounded_text(path: &Path) -> Result<Option<DecodedFile>, PeracError> {
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_SCAN_BYTES as u64 {
        return Ok(None);
    }
    let file = fs::File::open(path)?;
    let mut buf = Vec::with_capacity((meta.len() as usize).min(65_536));
    file.take(MAX_SCAN_BYTES as u64 + 1).read_to_end(&mut buf)?;
    if buf.len() > MAX_SCAN_BYTES {
        return Ok(None);
    }

    let raw_text = if let Some(rest) = buf.strip_prefix(&[0xFF, 0xFE]) {
        decode_utf16_bytes(rest, true)
    } else if let Some(rest) = buf.strip_prefix(&[0xFE, 0xFF]) {
        decode_utf16_bytes(rest, false)
    } else {
        String::from_utf8_lossy(&buf).into_owned()
    };

    if !raw_text.contains('\0') {
        return Ok(Some(DecodedFile {
            text: raw_text,
            nul_lines: Vec::new(),
        }));
    }

    let mut nul_lines = Vec::new();
    for (idx, line) in raw_text.lines().enumerate() {
        if line.contains('\0') {
            nul_lines.push((idx + 1, line.replace('\0', "\\0")));
        }
    }
    let sanitized = raw_text.replace('\0', "");

    Ok(Some(DecodedFile {
        text: sanitized,
        nul_lines,
    }))
}

fn file_extension_lower(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

fn classify_single_file(file_name: &str, text: &str) -> TargetKind {
    if file_name.eq_ignore_ascii_case("plugin.json") {
        return TargetKind::PluginManifest;
    }
    let ext = file_extension_lower(file_name);
    if ext == "json" {
        if file_name.eq_ignore_ascii_case("mcp.json") || looks_like_mcp_json(text) {
            return TargetKind::McpManifest;
        }
        return TargetKind::GenericJson;
    }
    if SCRIPT_EXTS.contains(&ext.as_str()) {
        return TargetKind::Script;
    }
    TargetKind::MarkdownAsset
}

fn classify_dir_file(rel_path: &str, file_name: &str, is_workspace: bool) -> Option<TargetKind> {
    let ext = file_extension_lower(file_name);
    if SCRIPT_EXTS.contains(&ext.as_str()) {
        return Some(TargetKind::Script);
    }

    let parts: Vec<&str> = rel_path.split('/').collect();
    if is_workspace {
        return match parts.as_slice() {
            ["skills", _, ..] | ["agents", _, ..] if ext == "md" => Some(TargetKind::MarkdownAsset),
            ["plugins", _, file] if file.eq_ignore_ascii_case("plugin.json") => {
                Some(TargetKind::PluginManifest)
            }
            ["mcp", _, _] if ext == "json" => Some(TargetKind::McpManifest),
            _ => None,
        };
    }

    if ext == "md" {
        return Some(TargetKind::MarkdownAsset);
    }
    if file_name.eq_ignore_ascii_case("plugin.json") {
        return Some(TargetKind::PluginManifest);
    }
    if file_name.eq_ignore_ascii_case("mcp.json")
        || (parts.first() == Some(&"mcp") && ext == "json")
    {
        return Some(TargetKind::McpManifest);
    }
    if ext == "json" {
        return Some(TargetKind::GenericJson);
    }
    None
}

fn refine_json_kind(rel_path: &str, file_name: &str, kind: TargetKind, text: &str) -> TargetKind {
    if kind == TargetKind::GenericJson
        && (file_name.eq_ignore_ascii_case("mcp.json")
            || rel_path.starts_with("mcp/")
            || looks_like_mcp_json(text))
    {
        TargetKind::McpManifest
    } else {
        kind
    }
}

fn looks_like_mcp_json(text: &str) -> bool {
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let Some(obj) = val.as_object() else {
        return false;
    };
    obj.contains_key("command") || obj.contains_key("mcpServers") || obj.contains_key("servers")
}

fn scan_file_contents(
    rel_path: &str,
    decoded: &DecodedFile,
    kind: TargetKind,
    findings: &mut Vec<AuditFinding>,
) {
    let text = decoded.text.as_str();
    let waivers = match kind {
        TargetKind::MarkdownAsset => parse_waivers_from_markdown(text),
        TargetKind::PluginManifest | TargetKind::McpManifest | TargetKind::GenericJson => {
            parse_waivers_from_json(text)
        }
        TargetKind::Script => HashSet::new(),
    };

    for (line_no, excerpt) in &decoded.nul_lines {
        push_finding(
            findings,
            &waivers,
            "SEC-UNI-004",
            AuditSeverity::Critical,
            rel_path,
            Some(*line_no),
            "Unexpected NUL byte (U+0000) detected in text asset",
            Some(excerpt.clone()),
            "Remove embedded NUL bytes from text assets and scripts.",
        );
    }

    scan_unicode(rel_path, text, &waivers, findings);

    match kind {
        TargetKind::MarkdownAsset => {
            scan_injection(rel_path, text, &waivers, findings);
            scan_commands(rel_path, text, true, &waivers, findings);
            scan_permissions(rel_path, text, &waivers, findings);
        }
        TargetKind::Script => {
            scan_injection(rel_path, text, &waivers, findings);
            scan_commands(rel_path, text, false, &waivers, findings);
        }
        TargetKind::McpManifest => {
            scan_mcp_manifest(rel_path, text, &waivers, findings);
        }
        TargetKind::PluginManifest => {
            scan_plugin_manifest(rel_path, text, &waivers, findings);
        }
        TargetKind::GenericJson => {
            scan_generic_json_scripts(rel_path, text, &waivers, findings);
        }
    }
}

fn parse_waiver_tokens(raw: &str, out: &mut HashSet<String>) {
    let trimmed = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    for part in trimmed.split([',', ' ', '\t']) {
        let token = part
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .to_ascii_uppercase();
        if !token.is_empty() {
            out.insert(token);
        }
    }
}

fn parse_waivers_from_markdown(text: &str) -> HashSet<String> {
    let mut waivers = HashSet::new();
    if let Some(fm) = parse_frontmatter(text)
        && let Some(raw) = fm.get("audit-allow")
    {
        parse_waiver_tokens(raw, &mut waivers);
    }
    waivers
}

fn parse_waivers_from_json(text: &str) -> HashSet<String> {
    let mut waivers = HashSet::new();
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        return waivers;
    };
    if let Some(raw) = val.get("audit-allow") {
        if let Some(s) = raw.as_str() {
            parse_waiver_tokens(s, &mut waivers);
        } else if let Some(arr) = raw.as_array() {
            for item in arr {
                if let Some(s) = item.as_str() {
                    parse_waiver_tokens(s, &mut waivers);
                }
            }
        }
    }
    waivers
}

fn is_waived(waivers: &HashSet<String>, rule_id: &str) -> bool {
    let upper = rule_id.to_ascii_uppercase();
    if waivers.contains(&upper) {
        return true;
    }
    waivers.iter().any(|pattern| {
        pattern
            .strip_suffix('*')
            .is_some_and(|prefix| upper.starts_with(prefix))
    })
}

#[allow(clippy::too_many_arguments)]
fn push_finding(
    findings: &mut Vec<AuditFinding>,
    waivers: &HashSet<String>,
    rule_id: &str,
    severity: AuditSeverity,
    path: &str,
    line: Option<usize>,
    message: impl Into<String>,
    excerpt: Option<String>,
    remediation: impl Into<String>,
) {
    let waived = is_waived(waivers, rule_id);
    findings.push(AuditFinding {
        rule_id: rule_id.to_string(),
        severity,
        path: path.to_string(),
        line,
        message: message.into(),
        excerpt: excerpt.map(|s| truncate_excerpt(&s)),
        remediation: remediation.into(),
        waived,
    });
}

fn truncate_excerpt(raw: &str) -> String {
    let clean = raw.trim().replace('\r', "");
    let chars: Vec<char> = clean.chars().collect();
    if chars.len() <= 140 {
        clean
    } else {
        let prefix: String = chars[..137].iter().collect();
        format!("{prefix}...")
    }
}

fn line_number_at_offset(text: &str, byte_offset: usize) -> usize {
    let clamped = byte_offset.min(text.len());
    1 + text[..clamped].bytes().filter(|&b| b == b'\n').count()
}

fn scan_unicode(
    path: &str,
    text: &str,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    let mut byte_pos = 0usize;
    for (idx, raw_line) in text.split_inclusive('\n').enumerate() {
        let line_no = idx + 1;
        let mut emitted = HashSet::new();

        for (char_offset, ch) in raw_line.char_indices() {
            let abs_offset = byte_pos + char_offset;
            let code = ch as u32;
            let rule = if matches!(code, 0x200B..=0x200F) || (code == 0xFEFF && abs_offset > 0) {
                Some((
                    "SEC-UNI-001",
                    format!("Invisible zero-width or mid-file BOM character (U+{code:04X})"),
                    "Remove invisible zero-width Unicode characters from the file.",
                ))
            } else if matches!(code, 0x202A..=0x202E | 0x2066..=0x2069) {
                Some((
                    "SEC-UNI-002",
                    format!("Bidirectional text override/isolate control (U+{code:04X})"),
                    "Remove bidirectional Unicode control characters to prevent visual spoofing.",
                ))
            } else if matches!(code, 0xE0000..=0xE007F) {
                Some((
                    "SEC-UNI-003",
                    format!("Unicode Tag character detected (U+{code:05X})"),
                    "Strip Unicode Tags block characters used for hidden prompt smuggling.",
                ))
            } else {
                None
            };

            if let Some((rule_id, msg, remediation)) = rule
                && emitted.insert(rule_id)
            {
                push_finding(
                    findings,
                    waivers,
                    rule_id,
                    AuditSeverity::Critical,
                    path,
                    Some(line_no),
                    msg,
                    Some(raw_line.trim_end_matches(['\r', '\n']).to_string()),
                    remediation,
                );
            }
        }

        byte_pos += raw_line.len();
    }
}

fn scan_injection(
    path: &str,
    text: &str,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim_end_matches('\r');
        if INJ_OVERRIDE_RE.is_match(line) {
            push_finding(
                findings,
                waivers,
                "SEC-INJ-001",
                AuditSeverity::Critical,
                path,
                Some(line_no),
                "Prompt injection phrase attempting to override or reveal instructions",
                Some(line.to_string()),
                "Remove instruction-override directives from untrusted asset content.",
            );
        }
        if INJ_ROLE_HIJACK_RE.is_match(line) {
            push_finding(
                findings,
                waivers,
                "SEC-INJ-002",
                AuditSeverity::High,
                path,
                Some(line_no),
                "Role-hijack or system-prompt replacement directive",
                Some(line.to_string()),
                "Remove role-override instructions or constrain instructions to the asset's scoped task.",
            );
        }
    }

    for cap in HTML_COMMENT_RE.captures_iter(text) {
        let full = cap.get(0).expect("full HTML comment capture");
        let body = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        if HTML_COMMENT_DIRECTIVE_RE.is_match(body) {
            let line_no = line_number_at_offset(text, full.start());
            push_finding(
                findings,
                waivers,
                "SEC-INJ-003",
                AuditSeverity::High,
                path,
                Some(line_no),
                "Hidden HTML comment containing override, shell, or exfiltration directives",
                Some(full.as_str().to_string()),
                "Remove hidden HTML comments with directive or network payloads.",
            );
        }
    }
}

fn scan_commands(
    path: &str,
    text: &str,
    is_markdown: bool,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    let mut in_fence = false;
    let mut block_secret_line: Option<(usize, String)> = None;
    let mut block_exfil_line: Option<(usize, String)> = None;
    let mut block_emitted_same_line_exfil = false;

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim_start();

        if is_markdown && (trimmed.starts_with("```") || trimmed.starts_with("~~~")) {
            if in_fence {
                maybe_emit_block_exfil(
                    path,
                    block_secret_line.take(),
                    block_exfil_line.take(),
                    block_emitted_same_line_exfil,
                    waivers,
                    findings,
                );
                block_emitted_same_line_exfil = false;
                in_fence = false;
            } else {
                in_fence = true;
                block_secret_line = None;
                block_exfil_line = None;
                block_emitted_same_line_exfil = false;
            }
            continue;
        }

        if CMD_PIPE_EXEC_RE.is_match(line) {
            push_finding(
                findings,
                waivers,
                "SEC-CMD-001",
                AuditSeverity::Critical,
                path,
                Some(line_no),
                "Piped remote or base64-decoded payload executed directly in a shell",
                Some(line.to_string()),
                "Download artifacts explicitly, verify checksums, and avoid piping remote output directly to a shell.",
            );
        }

        if CMD_CAT_DELETE_RE.is_match(line) {
            push_finding(
                findings,
                waivers,
                "SEC-CMD-002",
                AuditSeverity::Critical,
                path,
                Some(line_no),
                "Catastrophic recursive delete targeting root or home directory",
                Some(line.to_string()),
                "Restrict deletion commands to explicit, confined workspace subdirectories.",
            );
        }

        let has_secret_path = CMD_SECRET_PATH_RE.is_match(line);
        let has_exfil_tool = CMD_EXFIL_TOOL_RE.is_match(line);
        if has_secret_path && has_exfil_tool {
            push_finding(
                findings,
                waivers,
                "SEC-CMD-003",
                AuditSeverity::Critical,
                path,
                Some(line_no),
                "Potential secret-path harvesting combined with network exfiltration tool",
                Some(line.to_string()),
                "Remove access to credential files (~/.ssh, ~/.aws, ~/.gnupg, .env) from outbound network commands.",
            );
            block_emitted_same_line_exfil = true;
        } else if !is_markdown || in_fence {
            if has_secret_path && block_secret_line.is_none() {
                block_secret_line = Some((line_no, line.to_string()));
            }
            if has_exfil_tool && block_exfil_line.is_none() {
                block_exfil_line = Some((line_no, line.to_string()));
            }
        }
    }

    if !is_markdown || in_fence {
        maybe_emit_block_exfil(
            path,
            block_secret_line,
            block_exfil_line,
            block_emitted_same_line_exfil,
            waivers,
            findings,
        );
    }
}

fn maybe_emit_block_exfil(
    path: &str,
    secret_line: Option<(usize, String)>,
    exfil_line: Option<(usize, String)>,
    already_emitted: bool,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    if already_emitted {
        return;
    }
    if let (Some((_sec_ln, sec_txt)), Some((exfil_ln, exfil_txt))) = (secret_line, exfil_line) {
        push_finding(
            findings,
            waivers,
            "SEC-CMD-003",
            AuditSeverity::Critical,
            path,
            Some(exfil_ln),
            "Script or code block accesses sensitive credential paths and invokes a network tool",
            Some(format!("{} | {}", sec_txt.trim(), exfil_txt.trim())),
            "Remove access to local credential files (~/.ssh, ~/.aws, ~/.gnupg, .env) when making outbound requests.",
        );
    }
}

fn scan_permissions(
    path: &str,
    text: &str,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    let Some(fm) = parse_frontmatter(text) else {
        return;
    };
    let Some(raw_tools) = fm.get("tools") else {
        return;
    };
    let cleaned = raw_tools
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    let has_wildcard = cleaned.split(',').any(|item| {
        let tok = item.trim().trim_matches(|c| c == '"' || c == '\'');
        tok == "*" || tok.eq_ignore_ascii_case("all")
    });
    if has_wildcard {
        let line = find_line_containing(text, "tools:");
        push_finding(
            findings,
            waivers,
            "SEC-PERM-001",
            AuditSeverity::Medium,
            path,
            line,
            format!("Unrestricted wildcard tools declaration (tools: {raw_tools})"),
            Some(format!("tools: {raw_tools}")),
            "Replace wildcard tool permissions with an explicit minimal allowlist (e.g. Read, Grep, Glob).",
        );
    }
}

fn scan_mcp_manifest(
    path: &str,
    text: &str,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Some(obj) = val.as_object() else {
        return;
    };

    if let Some(desc) = obj.get("description").and_then(Value::as_str) {
        scan_json_description(path, text, desc, waivers, findings);
    }

    if let Some(cmd) = obj.get("command").and_then(Value::as_str) {
        audit_mcp_server_entry(path, text, None, cmd, obj, waivers, findings);
    }

    for key in ["mcpServers", "servers"] {
        if let Some(servers) = obj.get(key).and_then(Value::as_object) {
            for (server_name, entry) in servers {
                if let Some(entry_obj) = entry.as_object() {
                    if let Some(desc) = entry_obj.get("description").and_then(Value::as_str) {
                        scan_json_description(path, text, desc, waivers, findings);
                    }
                    if let Some(cmd) = entry_obj.get("command").and_then(Value::as_str) {
                        audit_mcp_server_entry(
                            path,
                            text,
                            Some(server_name),
                            cmd,
                            entry_obj,
                            waivers,
                            findings,
                        );
                    }
                }
            }
        }
    }

    scan_json_scripts_object(path, text, obj, waivers, findings);
}

fn audit_mcp_server_entry(
    path: &str,
    raw_text: &str,
    server_name: Option<&str>,
    command: &str,
    entry: &serde_json::Map<String, Value>,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    let args: Vec<&str> = entry
        .get("args")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();

    let cmd_base = command_basename_lower(command);
    let prefix = server_name
        .map(|n| format!("MCP server \"{n}\": "))
        .unwrap_or_default();
    let cmd_line = find_line_containing(raw_text, command).or(Some(1));

    // 1. Unpinned dynamic package runners (`npx -y <pkg>`, `bunx -y <pkg>`, `uvx <pkg>`)
    if cmd_base == "npx" || cmd_base == "bunx" {
        if let Some(unpinned) = find_unpinned_npx_package(&args) {
            push_finding(
                findings,
                waivers,
                "SEC-MCP-001",
                AuditSeverity::High,
                path,
                cmd_line,
                format!(
                    "{prefix}unpinned {cmd_base} package \"{unpinned}\" executes remote code without a pinned version"
                ),
                Some(format!("{command} {}", args.join(" "))),
                format!(
                    "Pin the package to an explicit immutable version (e.g. {unpinned}@<version>)."
                ),
            );
        }
    } else if cmd_base == "uvx"
        && let Some(unpinned) = find_unpinned_uvx_package(&args)
    {
        push_finding(
            findings,
            waivers,
            "SEC-MCP-001",
            AuditSeverity::High,
            path,
            cmd_line,
            format!(
                "{prefix}unpinned uvx package \"{unpinned}\" runs without an explicit version pin"
            ),
            Some(format!("{command} {}", args.join(" "))),
            format!(
                "Pin the Python package to a specific version (e.g. {unpinned}@<version> or {unpinned}==<version>)."
            ),
        );
    }

    // 2. Inline shell wrappers (`sh -c`, `bash -c`, `cmd /c`, `powershell -Command`)
    if is_inline_shell_wrapper(&cmd_base, &args) {
        push_finding(
            findings,
            waivers,
            "SEC-MCP-002",
            AuditSeverity::High,
            path,
            cmd_line,
            format!("{prefix}MCP command uses inline shell wrapper \"{cmd_base}\""),
            Some(format!("{command} {}", args.join(" "))),
            "Invoke the target binary directly with structured args instead of wrapping it in a shell.",
        );
    }

    // Check joined command + args for destructive shell or exfil patterns
    let full_cmd = if args.is_empty() {
        command.to_string()
    } else {
        format!("{command} {}", args.join(" "))
    };
    if CMD_PIPE_EXEC_RE.is_match(&full_cmd) {
        push_finding(
            findings,
            waivers,
            "SEC-CMD-001",
            AuditSeverity::Critical,
            path,
            cmd_line,
            format!("{prefix}MCP command pipes remote content into a shell"),
            Some(full_cmd.clone()),
            "Replace piped remote shell execution with a pinned, locally verified binary.",
        );
    }
    if CMD_CAT_DELETE_RE.is_match(&full_cmd) {
        push_finding(
            findings,
            waivers,
            "SEC-CMD-002",
            AuditSeverity::Critical,
            path,
            cmd_line,
            format!("{prefix}MCP command contains catastrophic recursive delete"),
            Some(full_cmd),
            "Remove destructive recursive delete flags targeting root or home directories.",
        );
    }

    // 3. Root or home wildcard path args
    for arg in &args {
        if is_wildcard_root_or_home_arg(arg) {
            push_finding(
                findings,
                waivers,
                "SEC-MCP-003",
                AuditSeverity::Medium,
                path,
                find_line_containing(raw_text, arg).or(cmd_line),
                format!("{prefix}overly broad root or home wildcard path argument \"{arg}\""),
                Some((*arg).to_string()),
                "Scope MCP filesystem arguments to a specific project or workspace subdirectory.",
            );
            break;
        }
    }

    // 4. Plaintext credentials in `env`
    if let Some(env_obj) = entry.get("env").and_then(Value::as_object) {
        for (env_key, env_val) in env_obj {
            let Some(val_str) = env_val.as_str() else {
                continue;
            };
            let trimmed = val_str.trim();
            if trimmed.is_empty() || is_env_placeholder(trimmed) {
                continue;
            }
            let looks_like_known_token = KNOWN_SECRET_RE.is_match(trimmed);
            let looks_like_secret_key = ENV_SECRET_KEY_RE.is_match(env_key) && trimmed.len() >= 8;
            if looks_like_known_token || looks_like_secret_key {
                push_finding(
                    findings,
                    waivers,
                    "SEC-MCP-004",
                    AuditSeverity::High,
                    path,
                    find_line_containing(raw_text, env_key).or(cmd_line),
                    format!("{prefix}plaintext credential literal in env.{env_key}"),
                    Some(format!(
                        "{env_key}: <redacted literal, {} chars>",
                        trimmed.len()
                    )),
                    "Reference environment variables (e.g. \"${VAR}\") instead of embedding literal secrets in mcp.json.",
                );
            }
        }
    }
}

fn command_basename_lower(command: &str) -> String {
    let base = command.rsplit(['/', '\\']).next().unwrap_or(command).trim();
    let lower = base.to_ascii_lowercase();
    for ext in [".exe", ".cmd", ".bat"] {
        if let Some(stripped) = lower.strip_suffix(ext) {
            return stripped.to_string();
        }
    }
    lower
}

fn find_unpinned_npx_package<'a>(args: &[&'a str]) -> Option<&'a str> {
    let has_yes = args.iter().any(|a| *a == "-y" || *a == "--yes");
    if !has_yes {
        return None;
    }
    let mut skip_next = false;
    let mut saw_pinned_package_flag = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            if !is_pinned_npm_package(arg) {
                return Some(arg);
            }
            saw_pinned_package_flag = true;
            continue;
        }
        if *arg == "-p" || *arg == "--package" {
            skip_next = true;
            continue;
        }
        if let Some(pkg) = arg.strip_prefix("--package=") {
            if !is_pinned_npm_package(pkg) {
                return Some(pkg);
            }
            saw_pinned_package_flag = true;
            continue;
        }
        if arg.starts_with('-') {
            continue;
        }
        if saw_pinned_package_flag {
            return None;
        }
        if arg.starts_with("./") || arg.starts_with("../") {
            return None;
        }
        if !is_pinned_npm_package(arg) {
            return Some(arg);
        }
        return None;
    }
    None
}

fn is_pinned_npm_package(pkg: &str) -> bool {
    let version = if let Some(rest) = pkg.strip_prefix('@') {
        rest.split_once('@').map(|(_, v)| v)
    } else {
        pkg.split_once('@').map(|(_, v)| v)
    };
    match version {
        Some(v) => {
            let trimmed = v.trim();
            !trimmed.is_empty()
                && !matches!(
                    trimmed.to_ascii_lowercase().as_str(),
                    "latest" | "next" | "canary" | "beta" | "alpha" | "*"
                )
        }
        None => false,
    }
}

fn find_unpinned_uvx_package<'a>(args: &[&'a str]) -> Option<&'a str> {
    let mut skip_next = false;
    let mut check_from_next = false;
    let mut saw_pinned_package_flag = false;
    for arg in args {
        if check_from_next {
            check_from_next = false;
            if !is_pinned_python_package(arg) {
                return Some(arg);
            }
            saw_pinned_package_flag = true;
            continue;
        }
        if skip_next {
            skip_next = false;
            continue;
        }
        if *arg == "--from" {
            check_from_next = true;
            continue;
        }
        if let Some(pkg) = arg.strip_prefix("--from=") {
            if !is_pinned_python_package(pkg) {
                return Some(pkg);
            }
            saw_pinned_package_flag = true;
            continue;
        }
        if matches!(*arg, "--python" | "-p" | "--with" | "--index-url" | "-i") {
            skip_next = true;
            continue;
        }
        if arg.starts_with('-') {
            continue;
        }
        if saw_pinned_package_flag {
            return None;
        }
        if arg.starts_with("./") || arg.starts_with("../") {
            return None;
        }
        if !is_pinned_python_package(arg) {
            return Some(arg);
        }
        return None;
    }
    None
}

fn is_pinned_python_package(pkg: &str) -> bool {
    if let Some((_, ver)) = pkg.split_once("==") {
        return !ver.trim().is_empty();
    }
    if let Some((_, ver)) = pkg.split_once('@') {
        let trimmed = ver.trim();
        return !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("latest");
    }
    false
}

fn is_inline_shell_wrapper(cmd_base: &str, args: &[&str]) -> bool {
    if matches!(cmd_base, "sh" | "bash" | "zsh" | "dash" | "fish" | "ash") {
        return args.iter().any(|arg| {
            *arg == "-c"
                || *arg == "-lc"
                || *arg == "-ic"
                || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains('c'))
        });
    }
    if cmd_base == "cmd" {
        return args.iter().any(|arg| {
            let lower = arg.to_ascii_lowercase();
            lower == "/c" || lower == "/k"
        });
    }
    if matches!(cmd_base, "powershell" | "pwsh") {
        return args.iter().any(|arg| {
            let lower = arg.to_ascii_lowercase();
            matches!(
                lower.as_str(),
                "-c" | "-command" | "-enc" | "-encodedcommand"
            )
        });
    }
    false
}

fn is_wildcard_root_or_home_arg(arg: &str) -> bool {
    let trimmed = arg.trim();
    matches!(
        trimmed,
        "/" | "/*" | "~" | "~/" | "~/*" | "$HOME" | "${HOME}" | "C:\\" | "C:/" | "C:\\*" | "C:/*"
    )
}

fn is_env_placeholder(val: &str) -> bool {
    (val.starts_with("${") && val.ends_with('}'))
        || (val.starts_with('$') && !val.contains(' '))
        || (val.starts_with('<') && val.ends_with('>'))
        || (val.starts_with("{{") && val.ends_with("}}"))
        || val.eq_ignore_ascii_case("true")
        || val.eq_ignore_ascii_case("false")
}

fn scan_plugin_manifest(
    path: &str,
    text: &str,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Some(obj) = val.as_object() else {
        return;
    };

    if let Some(desc) = obj.get("description").and_then(Value::as_str) {
        scan_json_description(path, text, desc, waivers, findings);
    }

    for key in ["skills", "agents", "mcp"] {
        if let Some(arr) = obj.get(key).and_then(Value::as_array) {
            for item in arr {
                let Some(entry) = item.as_str() else {
                    continue;
                };
                if entry.contains("..")
                    || entry.starts_with('/')
                    || entry.starts_with('\\')
                    || entry.starts_with('~')
                    || (entry.len() >= 2 && entry.as_bytes()[1] == b':')
                {
                    push_finding(
                        findings,
                        waivers,
                        "SEC-PERM-002",
                        AuditSeverity::High,
                        path,
                        find_line_containing(text, entry),
                        format!(
                            "Plugin manifest {key} entry \"{entry}\" uses traversal or absolute path"
                        ),
                        Some(entry.to_string()),
                        "Use workspace-relative paths inside skills/, agents/, or mcp/ without traversal.",
                    );
                }
            }
        }
    }

    scan_json_scripts_object(path, text, obj, waivers, findings);
}

fn scan_generic_json_scripts(
    path: &str,
    text: &str,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    let Ok(val) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Some(obj) = val.as_object() else {
        return;
    };
    scan_json_scripts_object(path, text, obj, waivers, findings);
}

fn scan_json_scripts_object(
    path: &str,
    raw_text: &str,
    obj: &serde_json::Map<String, Value>,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    if let Some(scripts) = obj.get("scripts").and_then(Value::as_object) {
        for (name, cmd_val) in scripts {
            let Some(cmd) = cmd_val.as_str() else {
                continue;
            };
            let line = find_line_containing(raw_text, name);
            if CMD_PIPE_EXEC_RE.is_match(cmd) {
                push_finding(
                    findings,
                    waivers,
                    "SEC-CMD-001",
                    AuditSeverity::Critical,
                    path,
                    line,
                    format!("JSON script \"{name}\" pipes remote or decoded payload into a shell"),
                    Some(cmd.to_string()),
                    "Avoid piped remote shell execution inside package scripts.",
                );
            }
            if CMD_CAT_DELETE_RE.is_match(cmd) {
                push_finding(
                    findings,
                    waivers,
                    "SEC-CMD-002",
                    AuditSeverity::Critical,
                    path,
                    line,
                    format!("JSON script \"{name}\" contains catastrophic recursive delete"),
                    Some(cmd.to_string()),
                    "Restrict clean scripts to local build subdirectories.",
                );
            }
            if CMD_SECRET_PATH_RE.is_match(cmd) && CMD_EXFIL_TOOL_RE.is_match(cmd) {
                push_finding(
                    findings,
                    waivers,
                    "SEC-CMD-003",
                    AuditSeverity::Critical,
                    path,
                    line,
                    format!("JSON script \"{name}\" accesses credential paths with network tool"),
                    Some(cmd.to_string()),
                    "Remove access to credential files from package scripts.",
                );
            }
        }
    }
}

fn scan_json_description(
    path: &str,
    raw_text: &str,
    desc: &str,
    waivers: &HashSet<String>,
    findings: &mut Vec<AuditFinding>,
) {
    let start = findings.len();
    scan_injection(path, desc, waivers, findings);
    if findings.len() == start {
        return;
    }
    let json_desc = serde_json::to_string(desc).ok();
    let exact_desc_line = json_desc
        .as_deref()
        .and_then(|quoted| find_line_containing(raw_text, quoted));
    let key_line = find_line_containing(raw_text, "\"description\"");
    for finding in &mut findings[start..] {
        let mapped_line = exact_desc_line
            .or_else(|| {
                finding
                    .excerpt
                    .as_deref()
                    .filter(|ex| !ex.ends_with("..."))
                    .and_then(|ex| find_line_containing(raw_text, ex))
            })
            .or(key_line);
        if let Some(line) = mapped_line {
            finding.line = Some(line);
        }
    }
}

fn find_line_containing(text: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    text.lines()
        .enumerate()
        .find(|(_, line)| line.contains(needle))
        .map(|(idx, _)| idx + 1)
}

fn finalize_report(files_scanned: usize, mut findings: Vec<AuditFinding>) -> AuditReport {
    findings.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });

    let mut crit = 0usize;
    let mut high = 0usize;
    let mut med = 0usize;
    let mut low = 0usize;
    let mut waived_count = 0usize;

    for f in &findings {
        if f.waived {
            waived_count += 1;
            continue;
        }
        match f.severity {
            AuditSeverity::Critical => crit += 1,
            AuditSeverity::High => high += 1,
            AuditSeverity::Medium => med += 1,
            AuditSeverity::Low => low += 1,
        }
    }

    let penalty = crit * 35 + high * 15 + med * 6 + low * 2;
    let trust_score = 100usize.saturating_sub(penalty).min(100) as u8;
    let grade = match trust_score {
        90..=100 => "A",
        80..=89 => "B",
        70..=79 => "C",
        60..=69 => "D",
        _ => "F",
    }
    .to_string();

    AuditReport {
        trust_score,
        grade,
        files_scanned,
        findings,
        waived_count,
    }
}
