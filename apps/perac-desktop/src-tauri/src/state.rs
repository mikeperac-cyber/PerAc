use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use perac_core::provider::{OllamaProvider, ProviderKind};
use perac_core::{PeracError, Workspace};
use serde::{Deserialize, Serialize};

static SETTINGS_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Persisted desktop application settings stored in `<config_dir>/perac/settings.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub workspace_path: PathBuf,
    pub ollama_url: String,
    #[serde(default)]
    pub provider: ProviderKind,
    #[serde(default)]
    pub api_url: Option<String>,
    pub budget_limit: Option<usize>,
    pub stale_days: u64,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            workspace_path: Workspace::resolve_default(None),
            ollama_url: OllamaProvider::new(None).base_url().to_string(),
            provider: ProviderKind::Ollama,
            api_url: None,
            budget_limit: Some(800),
            stale_days: 90,
        }
    }
}

impl AppSettings {
    fn normalized(mut self) -> Result<Self, PeracError> {
        if self.workspace_path.as_os_str().is_empty()
            || self.workspace_path.to_string_lossy().trim().is_empty()
        {
            return Err(PeracError::Validation(
                "workspace path cannot be empty".to_string(),
            ));
        }
        let provider = OllamaProvider::new(Some(self.ollama_url));
        self.ollama_url = provider.base_url().to_string();
        self.api_url = self
            .api_url
            .map(|url| url.trim().to_string())
            .filter(|url| !url.is_empty());
        Ok(self)
    }
}

/// RAII guard that keeps [`AppState::is_mutating`] `true` while an app-triggered mutation runs.
pub struct MutationGuard {
    mutating: Arc<AtomicBool>,
    depth: Arc<Mutex<usize>>,
    last_mutation_at: Arc<Mutex<Option<Instant>>>,
}

impl Drop for MutationGuard {
    fn drop(&mut self) {
        let mut depth = self.depth.lock().unwrap_or_else(|e| e.into_inner());
        *depth = depth.saturating_sub(1);
        if *depth == 0 {
            let mut ts = self
                .last_mutation_at
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *ts = Some(Instant::now());
            self.mutating.store(false, Ordering::SeqCst);
        }
    }
}

struct AppStateInner {
    settings: Mutex<AppSettings>,
    settings_path: PathBuf,
    mutating: Arc<AtomicBool>,
    mutation_depth: Arc<Mutex<usize>>,
    last_mutation_at: Arc<Mutex<Option<Instant>>>,
}

/// Shared application state managed across Tauri commands, tray, and filesystem watcher.
#[derive(Clone)]
pub struct AppState {
    inner: Arc<AppStateInner>,
}

impl AppState {
    /// Returns the default platform config path (`<config_dir>/perac/settings.json`).
    pub fn default_settings_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| {
                dirs::home_dir()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join(".config")
            })
            .join("perac")
            .join("settings.json")
    }

    /// Loads persisted settings from the default platform config directory, falling back to defaults.
    pub fn load_default() -> Self {
        let path = Self::default_settings_path();
        let settings = load_settings_file(&path).unwrap_or_default();
        Self::with_settings_path(path, settings)
    }

    /// Creates an [`AppState`] backed by an explicit `settings_path` and initial `settings`.
    pub fn with_settings_path(settings_path: PathBuf, settings: AppSettings) -> Self {
        Self {
            inner: Arc::new(AppStateInner {
                settings: Mutex::new(settings),
                settings_path,
                mutating: Arc::new(AtomicBool::new(false)),
                mutation_depth: Arc::new(Mutex::new(0)),
                last_mutation_at: Arc::new(Mutex::new(None)),
            }),
        }
    }

    /// Returns the path where settings JSON is persisted.
    pub fn settings_path(&self) -> &Path {
        &self.inner.settings_path
    }

    /// Returns a snapshot of the current [`AppSettings`].
    pub fn settings(&self) -> AppSettings {
        self.inner
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Replaces and persists [`AppSettings`] atomically.
    pub fn update_settings(&self, updated: AppSettings) -> Result<AppSettings, PeracError> {
        self.modify_settings(|current| *current = updated)
    }

    /// Applies an atomic read-modify-write update to [`AppSettings`] and persists it.
    pub fn modify_settings(
        &self,
        f: impl FnOnce(&mut AppSettings),
    ) -> Result<AppSettings, PeracError> {
        let mut guard = self
            .inner
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut candidate = guard.clone();
        f(&mut candidate);
        let normalized = candidate.normalized()?;
        write_settings_atomic(&self.inner.settings_path, &normalized)?;
        *guard = normalized.clone();
        Ok(normalized)
    }

    /// Marks the state as performing an app-initiated filesystem mutation until the returned guard drops.
    pub fn begin_mutation(&self) -> MutationGuard {
        let mut depth = self
            .inner
            .mutation_depth
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *depth += 1;
        self.inner.mutating.store(true, Ordering::SeqCst);
        MutationGuard {
            mutating: Arc::clone(&self.inner.mutating),
            depth: Arc::clone(&self.inner.mutation_depth),
            last_mutation_at: Arc::clone(&self.inner.last_mutation_at),
        }
    }

    /// Returns `true` if at least one [`MutationGuard`] is currently active.
    pub fn is_mutating(&self) -> bool {
        self.inner.mutating.load(Ordering::SeqCst)
    }

    /// Returns `true` if a mutation is active or completed within `quiet_window`.
    pub fn is_in_mutation_quiet_window(&self, quiet_window: Duration) -> bool {
        if self.is_mutating() {
            return true;
        }
        let guard = self
            .inner
            .last_mutation_at
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.is_some_and(|at| Instant::now().saturating_duration_since(at) < quiet_window)
    }
}

fn load_settings_file(path: &Path) -> Option<AppSettings> {
    if !path.is_file() {
        return None;
    }
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(err) => {
            eprintln!("warning: failed to read {}: {err}", path.display());
            return None;
        }
    };
    match serde_json::from_str::<AppSettings>(&raw) {
        Ok(parsed) => match parsed.normalized() {
            Ok(valid) => Some(valid),
            Err(err) => {
                eprintln!(
                    "warning: invalid settings in {} ({err}); using defaults",
                    path.display()
                );
                None
            }
        },
        Err(err) => {
            eprintln!(
                "warning: failed to parse {} ({err}); using defaults",
                path.display()
            );
            None
        }
    }
}

fn write_settings_atomic(path: &Path, settings: &AppSettings) -> Result<(), PeracError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let mut rendered = serde_json::to_string_pretty(settings)?;
    rendered.push('\n');

    let seq = SETTINGS_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("settings.json");
    let tmp_path = path.with_file_name(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));

    fs::write(&tmp_path, rendered)?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(PeracError::Io(err));
    }
    Ok(())
}
