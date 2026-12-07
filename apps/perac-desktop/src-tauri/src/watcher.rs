use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, Debouncer, new_debouncer};
use perac_core::Workspace;
use perac_core::budget;
use perac_core::checks;
use perac_core::doctor::{self, DoctorOptions};
use perac_core::harness::{self, HarnessKind};
use perac_core::link_state::normalize_link_target;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;

use crate::commands;
use crate::state::{AppSettings, AppState};
use crate::tray;

/// Tauri event emitted whenever workspace/harness health is recomputed.
pub const HEALTH_UPDATED_EVENT: &str = "perac://health-updated";

const DEBOUNCE_WINDOW: Duration = Duration::from_millis(500);
const NOTIFICATION_COOLDOWN: Duration = Duration::from_secs(60);
const MUTATION_QUIET_WINDOW: Duration = Duration::from_secs(2);
const WATCH_SYNC_INTERVAL: Duration = Duration::from_secs(2);

/// Overall health classification derived from validation checks, harness links, and token budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthLevel {
    Ok,
    Drift,
    Error,
}

impl HealthLevel {
    /// Canonical lowercase label for display and tooltips.
    pub fn as_str(self) -> &'static str {
        match self {
            HealthLevel::Ok => "ok",
            HealthLevel::Drift => "drift",
            HealthLevel::Error => "error",
        }
    }
}

impl fmt::Display for HealthLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Compact workspace & harness health summary emitted to the tray and frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthSnapshot {
    pub level: HealthLevel,
    pub problems: usize,
    pub drifted_or_dangling: usize,
    pub over_budget: bool,
    pub summary: String,
}

/// Computes a [`HealthSnapshot`] by calling `perac-core` checks, doctor audit, and context budget.
pub fn compute_health_snapshot(
    ws: &Workspace,
    settings: &AppSettings,
    base_overrides: BTreeMap<HarnessKind, PathBuf>,
) -> HealthSnapshot {
    let check_report = checks::run(ws);
    let problems = check_report.problems.len();

    let doctor_res = doctor::audit(
        ws,
        &DoctorOptions {
            base_overrides,
            expected_mcps: vec!["perac".to_string()],
            ..DoctorOptions::default()
        },
    );

    let (drifted_or_dangling, other_doctor_errors, doctor_audit_err) = match doctor_res {
        Ok(report) => {
            let links: usize = report
                .per_harness
                .iter()
                .map(|h| h.drifted + h.dangling)
                .sum();
            // `doctor::audit` (with `fix: false`) pushes one error per drifted/dangling link plus
            // non-link errors such as invalid MCP configs; subtract `links` so drifted/dangling
            // links classify as `HealthLevel::Drift` while non-link errors classify as `Error`.
            let extra_errors = report.errors.len().saturating_sub(links);
            (links, extra_errors, None)
        }
        Err(err) => (0, 0, Some(err.to_string())),
    };

    let items = budget::measure(ws);
    let total_tokens = budget::total(&budget::carried(&items));
    let over_budget = settings
        .budget_limit
        .is_some_and(|limit| total_tokens > limit);

    let (level, summary) = if problems > 0 {
        (HealthLevel::Error, format!("{problems} check problem(s)"))
    } else if let Some(err_msg) = doctor_audit_err {
        (
            HealthLevel::Error,
            format!("Doctor audit failed: {err_msg}"),
        )
    } else if other_doctor_errors > 0 {
        (
            HealthLevel::Error,
            format!("{other_doctor_errors} harness error(s)"),
        )
    } else if drifted_or_dangling > 0 {
        let label = if drifted_or_dangling == 1 {
            "1 link drifted/dangling".to_string()
        } else {
            format!("{drifted_or_dangling} links drifted/dangling")
        };
        (HealthLevel::Drift, label)
    } else if over_budget {
        (HealthLevel::Drift, "Context budget over limit".to_string())
    } else {
        (HealthLevel::Ok, "All harnesses healthy".to_string())
    };

    HealthSnapshot {
        level,
        problems,
        drifted_or_dangling,
        over_budget,
        summary,
    }
}

/// Deduplicates consecutive identical alerts and suppresses notifications during mutations.
#[derive(Debug, Clone)]
pub struct NotificationGate {
    cooldown: Duration,
    last_alert: Option<(HealthLevel, String, Instant)>,
}

impl NotificationGate {
    /// Creates a new [`NotificationGate`] with the given duplicate-alert `cooldown`.
    pub fn new(cooldown: Duration) -> Self {
        Self {
            cooldown,
            last_alert: None,
        }
    }

    /// Returns `true` when `snapshot` should trigger an OS notification at `now`.
    pub fn should_notify(
        &mut self,
        snapshot: &HealthSnapshot,
        is_mutating: bool,
        now: Instant,
    ) -> bool {
        if snapshot.level == HealthLevel::Ok {
            self.last_alert = None;
            return false;
        }
        if is_mutating {
            return false;
        }
        if let Some((last_level, last_summary, last_at)) = &self.last_alert
            && *last_level == snapshot.level
            && last_summary == &snapshot.summary
            && now.saturating_duration_since(*last_at) < self.cooldown
        {
            return false;
        }

        self.last_alert = Some((snapshot.level, snapshot.summary.clone(), now));
        true
    }
}

/// Recomputes workspace health, updates the tray tooltip, and emits [`HEALTH_UPDATED_EVENT`].
pub fn refresh_health(app: &AppHandle, state: &AppState) -> Option<HealthSnapshot> {
    let settings = state.settings();
    if !commands::workspace_is_initialized(&settings.workspace_path) {
        tray::set_uninitialized_tooltip(app);
        return None;
    }

    let ws = match Workspace::open(settings.workspace_path.clone()) {
        Ok(ws) => ws,
        Err(err) => {
            eprintln!(
                "perac watcher: failed to open workspace {}: {err}",
                settings.workspace_path.display()
            );
            return None;
        }
    };

    let snapshot = compute_health_snapshot(&ws, &settings, BTreeMap::new());
    tray::update_status(app, &snapshot);
    if let Err(err) = app.emit(HEALTH_UPDATED_EVENT, &snapshot) {
        eprintln!("perac watcher: failed to emit {HEALTH_UPDATED_EVENT}: {err}");
    }
    Some(snapshot)
}

/// Immediately recomputes workspace health, updates the tray tooltip, and emits [`HEALTH_UPDATED_EVENT`].
pub fn refresh_now(app: &AppHandle, state: &AppState) {
    let _ = refresh_health(app, state);
}

/// Starts the debounced background filesystem watcher thread for workspace and harness roots.
pub fn start(app: AppHandle, state: AppState) {
    if let Err(err) = std::thread::Builder::new()
        .name("perac-watcher".to_string())
        .spawn(move || run_watcher_loop(app, state))
    {
        eprintln!("perac watcher: failed to spawn background thread: {err}");
    }
}

fn run_watcher_loop(app: AppHandle, state: AppState) {
    let (tx, rx) = std::sync::mpsc::channel::<DebounceEventResult>();
    let mut debouncer = match new_debouncer(DEBOUNCE_WINDOW, tx) {
        Ok(debouncer) => debouncer,
        Err(err) => {
            eprintln!("perac watcher: failed to create filesystem debouncer: {err}");
            return;
        }
    };

    let mut gate = NotificationGate::new(NOTIFICATION_COOLDOWN);
    let mut watched_roots = BTreeSet::new();
    let mut failed_roots = BTreeSet::new();
    let mut last_ws_path = state.settings().workspace_path;

    sync_watch_roots(
        &mut debouncer,
        &mut watched_roots,
        &mut failed_roots,
        &state,
        &mut last_ws_path,
    );
    evaluate_and_notify(&app, &state, &mut gate);

    loop {
        match rx.recv_timeout(WATCH_SYNC_INTERVAL) {
            Ok(Ok(events)) => {
                if events
                    .iter()
                    .any(|event| is_relevant_path(&event.path, &watched_roots))
                {
                    sync_watch_roots(
                        &mut debouncer,
                        &mut watched_roots,
                        &mut failed_roots,
                        &state,
                        &mut last_ws_path,
                    );
                    evaluate_and_notify(&app, &state, &mut gate);
                }
            }
            Ok(Err(err)) => {
                eprintln!("perac watcher: filesystem watch error: {err}");
            }
            Err(RecvTimeoutError::Timeout) => {
                let changed = sync_watch_roots(
                    &mut debouncer,
                    &mut watched_roots,
                    &mut failed_roots,
                    &state,
                    &mut last_ws_path,
                );
                if changed {
                    evaluate_and_notify(&app, &state, &mut gate);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Evaluates `compute_snapshot` while sampling the mutation quiet window both before and after
/// computation so a slow refresh cannot let the quiet window expire and emit false-positive alerts.
pub fn evaluate_notification_step(
    state: &AppState,
    gate: &mut NotificationGate,
    quiet_window: Duration,
    compute_snapshot: impl FnOnce() -> Option<HealthSnapshot>,
) -> Option<(HealthSnapshot, bool)> {
    let mutating_before = state.is_in_mutation_quiet_window(quiet_window);
    let snapshot = compute_snapshot()?;
    let suppressed = mutating_before || state.is_in_mutation_quiet_window(quiet_window);
    let should_notify = gate.should_notify(&snapshot, suppressed, Instant::now());
    Some((snapshot, should_notify))
}

fn evaluate_and_notify(app: &AppHandle, state: &AppState, gate: &mut NotificationGate) {
    if let Some((snapshot, true)) =
        evaluate_notification_step(state, gate, MUTATION_QUIET_WINDOW, || {
            refresh_health(app, state)
        })
    {
        send_os_notification(app, &snapshot);
    }
}

fn send_os_notification(app: &AppHandle, snapshot: &HealthSnapshot) {
    let title = match snapshot.level {
        HealthLevel::Error => "PerAc — Workspace Error",
        HealthLevel::Drift => "PerAc — Harness Drift",
        HealthLevel::Ok => "PerAc — Healthy",
    };
    if let Err(err) = app
        .notification()
        .builder()
        .title(title)
        .body(&snapshot.summary)
        .show()
    {
        eprintln!("perac watcher: failed to send OS notification: {err}");
    }
}

/// Collects existing directories to watch: `ws_path`, `<ws_path>/.perac-telemetry`, and
/// any existing harness roots from `candidate_harness_roots`.
pub fn collect_watch_roots_with<I>(ws_path: &Path, candidate_harness_roots: I) -> BTreeSet<PathBuf>
where
    I: IntoIterator<Item = PathBuf>,
{
    let mut desired = BTreeSet::new();
    if ws_path.is_dir() {
        desired.insert(ws_path.to_path_buf());
        let telemetry_dir = ws_path.join(".perac-telemetry");
        if telemetry_dir.is_dir() {
            desired.insert(telemetry_dir);
        }
    }
    for root in candidate_harness_roots {
        if root.is_dir() {
            desired.insert(root);
        }
    }
    desired
}

fn sync_watch_roots(
    debouncer: &mut Debouncer<RecommendedWatcher>,
    watched: &mut BTreeSet<PathBuf>,
    failed: &mut BTreeSet<PathBuf>,
    state: &AppState,
    last_ws_path: &mut PathBuf,
) -> bool {
    let ws_path = state.settings().workspace_path;
    let mut changed = *last_ws_path != ws_path;
    if changed {
        *last_ws_path = ws_path.clone();
    }

    let desired = collect_watch_roots_with(
        &ws_path,
        HarnessKind::ALL
            .into_iter()
            .map(|kind| harness::adapter(kind).default_root()),
    );

    failed.retain(|path| desired.contains(path));

    let stale: Vec<PathBuf> = watched.difference(&desired).cloned().collect();
    for path in stale {
        if let Err(err) = debouncer.watcher().unwatch(&path) {
            eprintln!("perac watcher: failed to unwatch {}: {err}", path.display());
        }
        watched.remove(&path);
        changed = true;
    }

    let added: Vec<PathBuf> = desired.difference(watched).cloned().collect();
    for path in added {
        if failed.contains(&path) {
            continue;
        }
        match debouncer.watcher().watch(&path, RecursiveMode::Recursive) {
            Ok(()) => {
                watched.insert(path);
                changed = true;
            }
            Err(err) => {
                eprintln!("perac watcher: failed to watch {}: {err}", path.display());
                failed.insert(path);
            }
        }
    }

    changed
}

/// Returns `true` if a filesystem change at `path` (relative to the longest matching
/// `watched_roots` prefix) should trigger a workspace health refresh.
pub fn is_relevant_path<I, P>(path: &Path, watched_roots: I) -> bool
where
    I: IntoIterator<Item = P>,
    P: AsRef<Path>,
{
    let rel = strip_matching_root(path, watched_roots);
    let mut saw_git = false;
    for component in rel.components() {
        let Some(name) = component.as_os_str().to_str() else {
            continue;
        };
        if matches!(
            name,
            "node_modules" | "target" | ".superpowers" | ".perac-evolution" | ".perac-history"
        ) {
            return false;
        }
        if saw_git {
            return name == "config";
        }
        if name == ".git" {
            saw_git = true;
        }
    }
    !saw_git
}

fn strip_matching_root<I, P>(path: &Path, watched_roots: I) -> PathBuf
where
    I: IntoIterator<Item = P>,
    P: AsRef<Path>,
{
    let norm_path = normalize_link_target(path);
    let path_comps: Vec<Component<'_>> = norm_path.components().collect();
    let mut best_match_len: Option<usize> = None;

    for root in watched_roots {
        let root_ref = root.as_ref();
        let matched_len = check_root_prefix(&path_comps, root_ref).or_else(|| {
            std::fs::canonicalize(root_ref)
                .ok()
                .and_then(|canon| check_root_prefix(&path_comps, &canon))
        });
        if let Some(len) = matched_len
            && best_match_len.is_none_or(|best| len > best)
        {
            best_match_len = Some(len);
        }
    }

    let start = best_match_len.unwrap_or(0);
    let mut rel = PathBuf::new();
    for comp in &path_comps[start..] {
        rel.push(comp.as_os_str());
    }
    rel
}

fn check_root_prefix(path_comps: &[Component<'_>], root: &Path) -> Option<usize> {
    let norm_root = normalize_link_target(root);
    let root_comps: Vec<Component<'_>> = norm_root.components().collect();
    if root_comps.is_empty() || path_comps.len() < root_comps.len() {
        return None;
    }
    let matches = path_comps[..root_comps.len()]
        .iter()
        .zip(root_comps.iter())
        .all(|(p, r)| {
            #[cfg(windows)]
            {
                p.as_os_str().to_string_lossy().to_lowercase()
                    == r.as_os_str().to_string_lossy().to_lowercase()
            }
            #[cfg(not(windows))]
            {
                p == r
            }
        });
    matches.then_some(root_comps.len())
}
