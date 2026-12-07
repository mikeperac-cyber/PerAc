use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, Debouncer, new_debouncer};
use perac_core::Workspace;
use perac_core::budget;
use perac_core::checks;
use perac_core::doctor::{self, DoctorOptions};
use perac_core::harness::{self, HarnessKind};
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
                if events.iter().any(|event| is_relevant_path(&event.path)) {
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

    let mut desired = BTreeSet::new();
    if ws_path.is_dir() {
        desired.insert(ws_path);
    }
    for kind in HarnessKind::ALL {
        let root = harness::adapter(kind).default_root();
        if root.is_dir() {
            desired.insert(root);
        }
    }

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

fn is_relevant_path(path: &Path) -> bool {
    let mut saw_git = false;
    for component in path.components() {
        let Some(name) = component.as_os_str().to_str() else {
            continue;
        };
        if matches!(name, "node_modules" | "target" | ".superpowers") {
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
