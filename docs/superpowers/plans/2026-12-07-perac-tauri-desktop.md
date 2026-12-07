# PerAc Tauri v2 Desktop Control Plane Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the lightweight Tauri v2 desktop control plane (`apps/perac-desktop`) linking directly against `perac-core` to provide system-tray health monitoring, a debounced background watcher with OS notifications, and a 4-view interactive GUI (Overview/Health, Catalogue & Profiles, Routing & Ollama Evals, Usage & Pruning).

**Architecture:** `apps/perac-desktop/src-tauri` is a thin Rust Tauri v2 crate inside the root Cargo workspace that depends directly on `perac-core` — zero Node sidecar, zero duplicated domain logic. Heavy operations (Ollama calls, transcript scans, sync/repair) execute off the UI thread via `tauri::async_runtime::spawn_blocking`. The frontend (`apps/perac-desktop/src`) is a clean, minimal Vite + TypeScript + React SPA talking solely through typed Tauri `invoke()` commands and watcher events.

**Tech Stack:** Rust 2024 + Tauri v2 (`tauri`, `tauri-plugin-notification`, `tauri-plugin-dialog`, `tauri-plugin-opener`, `notify`, `notify-debouncer-mini`), Vite + TypeScript + React (build-time only; compiled into static assets embedded in the native binary).

**Spec:** `docs/vision.md` (requires Subsystem 1: `docs/superpowers/plans/2026-12-07-perac-rust-core-cli.md` completed first)

## Global Constraints

- **Single source of truth:** `apps/perac-desktop/src-tauri` must call `perac-core` functions directly and never re-implement validation, linking, budgeting, routing, evals, or usage scanning.
- **Runtime dependency floor:** Zero Node.js or Bun runtime required at runtime (Node/pnpm is build-time only to bundle the static frontend into the Tauri binary).
- **Control plane, not an editor:** Manage profiles, statuses (`active` | `trial` | `deprecated`), harness sync/repair, pruning, and Ollama route/eval runs inside the app; open `SKILL.md` / agent files in the external editor (`$EDITOR` / OS default) for prose edits.
- **Cross-platform:** Must compile and work cleanly on Windows, macOS, and Linux, including paths with spaces.
- **Safety:** Never overwrite external harness files without backup preservation (delegated to `perac-core`); never shell-interpolate file paths when launching an external editor.

## Review Focus

- **Watcher feedback loops & notification spam:** App-initiated `sync` or `repair` mutates watched harness directories; the watcher must debounce events (e.g., 500ms) and suppress self-triggered notifications while throttling repeated identical alerts (pinned in Task 2).
- **UI thread responsiveness during slow operations:** Ollama eval/route runs and gigabyte transcript scans must run via `spawn_blocking` so window interactions and tray clicks never freeze (pinned in Task 1).
- **Missing workspace on first launch:** Opening the app before `~/.perac` exists must return an explicit `WorkspaceState::Uninitialized` state and render an onboarding flow (Create Empty / Create from Starter / Choose Existing Folder) rather than failing silently (pinned in Tasks 1 and 3).
- **External editor launching with spaces & unset `$EDITOR`:** Opening a skill path containing spaces must pass the path as a direct argv element (never via shell) and fall back to `tauri-plugin-opener` when `$EDITOR` is unset (pinned in Task 1).
- **Tray close-to-background & offline Ollama handling:** Closing the main window hides to the system tray (explicit Quit exits the process); if Ollama is stopped or returns an error, the Routing & Evals view surfaces a clear offline banner with retry rather than an unhandled rejection (pinned in Tasks 2 and 4).

---

## File Structure

```text
Cargo.toml                                        # Add "apps/perac-desktop/src-tauri" to workspace members
apps/perac-desktop/
  package.json                                    # Vite + React + TypeScript + @tauri-apps/api (build-time only)
  tsconfig.json
  vite.config.ts
  index.html
  src-tauri/
    Cargo.toml                                    # Depends on perac-core, tauri, notify, plugins
    tauri.conf.json                               # Window, tray, bundle config
    src/
      main.rs                                     # Entrypoint
      lib.rs                                      # Tauri builder, state setup, IPC command registration
      state.rs                                    # AppState (active workspace path, settings persistence, mutation lock)
      commands.rs                                 # Typed #[tauri::command] handlers calling perac-core via spawn_blocking
      tray.rs                                     # System tray icon state (Ok / Drift / Error) & quick-action menu
      watcher.rs                                  # Debounced notify watcher + throttled native OS notifications
  src/
    main.tsx
    App.tsx                                       # Navigation shell, workspace onboarding/switcher, watcher event listener
    api.ts                                        # Typed TypeScript wrappers around invoke() matching Rust DTOs
    styles.css                                    # Clean self-contained styling (light/dark tokens)
    views/
      Overview.tsx                                # Check findings, 4-harness health cards (Sync/Repair), profile budget meters
      Catalogue.tsx                               # Search/filter assets, status select, profile toggles, Import Skill, Open in Editor
      RoutingEvals.tsx                            # Ollama model selector, route runner + confusions, eval runner + judge + override
      UsagePrune.tsx                              # Transcript usage table, dead-weight alerts, prune scorecard + deprecate
```

---

### Task 1: Tauri v2 Shell, Persistent AppState & `perac-core` IPC Commands

**Files:**
- Modify: `Cargo.toml` (add `"apps/perac-desktop/src-tauri"` to workspace members)
- Create: `apps/perac-desktop/src-tauri/Cargo.toml`
- Create: `apps/perac-desktop/src-tauri/tauri.conf.json`
- Create: `apps/perac-desktop/src-tauri/src/main.rs`
- Create: `apps/perac-desktop/src-tauri/src/lib.rs`
- Create: `apps/perac-desktop/src-tauri/src/state.rs`
- Create: `apps/perac-desktop/src-tauri/src/commands.rs`
- Test: `apps/perac-desktop/src-tauri/tests/commands.rs`

**Interfaces:**
- Consumes: `perac_core::{workspace, index, catalog, profiles, checks, budget, sync, doctor, usage, prune, provider, route, evals}`
- Produces:
  - `AppSettings { pub workspace_path: PathBuf, pub ollama_url: String, pub budget_limit: Option<usize>, pub stale_days: u64 }`
  - `WorkspaceStatus` enum (`Ready { path: String }`, `Uninitialized { suggested_path: String }`)
  - Tauri IPC commands (all slow I/O wrapped in `spawn_blocking`, returning `Result<T, String>`):
    - `get_workspace_status()` -> `WorkspaceStatus`
    - `init_workspace(path: String, use_starter: bool)` -> `WorkspaceStatus`
    - `select_workspace(path: String)` -> `WorkspaceStatus`
    - `get_overview()` -> `OverviewDto` (`checks`, `harnesses`, `budgets`, `profile_budgets`)
    - `list_catalogue()` -> `CatalogueDto` (`assets`, `profiles`, `collisions`)
    - `set_asset_status(asset_path: String, status: Status)` -> `bool`
    - `set_profile_membership(profile: String, asset_type: AssetType, name: String, included: bool)` -> `()`
    - `import_skill(source_dir: String, name: Option<String>)` -> `String` (copies skill into workspace `skills/<name>`, updates `INDEX.md`)
    - `open_in_editor(rel_path: String)` -> `()` (confines path inside workspace, launches `$EDITOR` via `Command::new` argv or OS opener fallback)
    - `sync_harnesses(target: Option<HarnessKind>, profile: Option<String>, apply: bool)` -> `SyncReport`
    - `repair_harnesses(target: Option<HarnessKind>, apply: bool)` -> `DoctorReport`
    - `list_ollama_models()` -> `Vec<String>`
    - `run_route(model: Option<String>, timeout_secs: u64)` -> `RouteReport`
    - `run_eval(task_name: String, model: String, judge: Option<String>, timeout_secs: u64)` -> `EvalRunResult`
    - `override_eval_verdict(result_file: String, verdict: EvalVerdict, note: Option<String>)` -> `String`
    - `get_usage_and_prune(days: u64, stale_days: u64)` -> `UsagePruneDto`
    - `apply_prune(stale_days: u64)` -> `Vec<String>`

- [ ] **Step 1: Write the failing Rust tests in `apps/perac-desktop/src-tauri/tests/commands.rs`**

```rust
#[test]
fn uninitialized_workspace_reports_onboarding_state_and_init_starter_populates_it() {
    // Point AppState at a non-existent temp path -> assert WorkspaceStatus::Uninitialized
    // Call init_workspace_core(path, true) -> assert Ready and checks::run has 0 problems
}

#[test]
fn open_in_editor_rejects_escape_and_builds_safe_argv_for_paths_with_spaces() {
    // Workspace inside tempdir with a space in its name ("my workspace")
    // Assert path traversal "../outside.md" returns Err
    // Assert build_editor_invocation("code --wait", confined_path) produces program="code", args=["--wait", confined_path] without shell splitting the path
}

#[test]
fn set_profile_membership_and_import_skill_preserve_index_consistency() {
    // Import a fixture skill folder -> assert skills/<name>/SKILL.md exists and checks::run passes
    // Toggle profile membership on/off -> assert profile JSON updates cleanly
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p perac-desktop --test commands`
Expected: FAIL

- [ ] **Step 3: Implement `state.rs`, `commands.rs`, `lib.rs`, `main.rs`, and `tauri.conf.json`**

Keep command logic split into testable pure functions (`*_core(&Workspace, ...)`) called inside `spawn_blocking` by the `#[tauri::command]` wrappers; persist `AppSettings` in the platform app-config directory (`settings.json`); validate all relative paths with `ws.confine()`.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p perac-desktop --test commands`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml apps/perac-desktop/src-tauri
git commit -m "feat: scaffold Tauri v2 desktop crate with core IPC commands"
```

---

### Task 2: System Tray, Debounced Background Watcher & Native Notifications

**Files:**
- Create: `apps/perac-desktop/src-tauri/src/tray.rs`
- Create: `apps/perac-desktop/src-tauri/src/watcher.rs`
- Modify: `apps/perac-desktop/src-tauri/src/lib.rs` (wire tray, close-to-tray handler, watcher startup/retarget)
- Test: `apps/perac-desktop/src-tauri/tests/watcher.rs`

**Interfaces:**
- Consumes: `AppState`, `perac_core::{checks, doctor, budget}`
- Produces:
  - `HealthLevel` enum (`Ok`, `Drift`, `Error`)
  - `HealthSnapshot { pub level: HealthLevel, pub problems: usize, pub drifted_or_dangling: usize, pub over_budget: bool, pub summary: String }`
  - `NotificationGate` (deduplicates identical consecutive alerts and enforces a cooldown window + suppression guard during app-triggered mutations)
  - `tray::setup(app: &tauri::App) -> Result<(), tauri::Error>` & `tray::update_status(app: &AppHandle, snapshot: &HealthSnapshot)`
  - `watcher::start(app: AppHandle, state: SharedState)` — debounced 500ms `notify` watcher over workspace root and harness roots emitting `"perac://health-updated"` to frontend and updating tray + native notifications

- [ ] **Step 1: Write the failing tests in `apps/perac-desktop/src-tauri/tests/watcher.rs`**

```rust
#[test]
fn notification_gate_suppresses_self_mutations_and_throttles_duplicate_alerts() {
    // 1. Suppress window active -> gate.should_notify(&drift_snapshot, now) == false
    // 2. First drift alert -> true; identical alert 10s later -> false; transition to Error -> true
    // 3. Recovery back to Ok resets dedup state so a future drift alerts again
}

#[test]
fn compute_health_snapshot_classifies_ok_drift_and_error_states() {
    // Assert check problem -> Error; drifted/dangling link -> Drift; clean workspace + links -> Ok
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p perac-desktop --test watcher`
Expected: FAIL

- [ ] **Step 3: Implement `tray.rs` and `watcher.rs` and wire close-to-tray in `lib.rs`**

- Tray menu items: `Open PerAc`, `Sync All Harnesses`, `Run Doctor`, separator, `Quit` (only `Quit` calls `app.exit(0)`; `CloseRequested` hides the main window).
- Watcher debounces filesystem events by 500ms, calls `state.is_mutating()` to skip self-triggered sync/repair bursts, recomputes `HealthSnapshot`, updates tray tooltip/status, emits `"perac://health-updated"`, and sends a native notification via `tauri-plugin-notification` only when `NotificationGate::should_notify` returns `true`.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p perac-desktop --test watcher`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add apps/perac-desktop/src-tauri/src/tray.rs apps/perac-desktop/src-tauri/src/watcher.rs apps/perac-desktop/src-tauri/src/lib.rs apps/perac-desktop/src-tauri/tests/watcher.rs
git commit -m "feat: add system tray, debounced watcher, and throttled OS notifications"
```

---

### Task 3: Desktop Frontend Shell, Overview/Health & Catalogue/Profiles Views

**Files:**
- Create: `apps/perac-desktop/package.json`
- Create: `apps/perac-desktop/tsconfig.json`
- Create: `apps/perac-desktop/vite.config.ts`
- Create: `apps/perac-desktop/index.html`
- Create: `apps/perac-desktop/src/main.tsx`
- Create: `apps/perac-desktop/src/api.ts`
- Create: `apps/perac-desktop/src/styles.css`
- Create: `apps/perac-desktop/src/App.tsx`
- Create: `apps/perac-desktop/src/views/Overview.tsx`
- Create: `apps/perac-desktop/src/views/Catalogue.tsx`
- Test: `apps/perac-desktop/src/api.test.ts` (Vitest unit tests for DTO mapping & view state helpers)

**Interfaces:**
- Consumes: Tauri IPC commands from Task 1 (`get_workspace_status`, `init_workspace`, `select_workspace`, `get_overview`, `list_catalogue`, `set_asset_status`, `set_profile_membership`, `import_skill`, `open_in_editor`, `sync_harnesses`, `repair_harnesses`) and `"perac://health-updated"` event from Task 2
- Produces:
  - Typed `api.ts` module wrapping every IPC command
  - Onboarding flow when `WorkspaceStatus` is `Uninitialized` (Create Empty / Create from Starter / Open Existing Folder via `tauri-plugin-dialog`)
  - `Overview` view: ranked check findings, 4-harness link health cards (`claude`, `codex`, `cursor`, `gemini`) with Dry-Run preview + 1-click **Sync** / **Repair**, profile token budget bars
  - `Catalogue` view: search + type/status filter, inline `active` / `trial` / `deprecated` selector, per-profile checkboxes, token cost & overlap warnings, **Import Skill** button, **Open in Editor** button

- [ ] **Step 1: Scaffold Vite + React + TypeScript project and write failing frontend tests (`src/api.test.ts`)**

Test onboarding state detection, catalogue filtering (query + type + status), and dry-run vs. apply sync confirmation state.

- [ ] **Step 2: Run frontend test to verify it fails**

Run: `pnpm --dir apps/perac-desktop test`
Expected: FAIL

- [ ] **Step 3: Implement `api.ts`, `styles.css`, `App.tsx`, `Overview.tsx`, and `Catalogue.tsx`**

Subscribe to `"perac://health-updated"` in `App.tsx` to refresh `Overview` automatically when background changes happen; keep all mutations showing explicit error banners on failure.

- [ ] **Step 4: Run frontend tests and TypeScript build**

Run: `pnpm --dir apps/perac-desktop test && pnpm --dir apps/perac-desktop build`
Expected: PASS and `dist/` builds cleanly with 0 TypeScript errors

- [ ] **Step 5: Commit**

```bash
git add apps/perac-desktop/package.json apps/perac-desktop/tsconfig.json apps/perac-desktop/vite.config.ts apps/perac-desktop/index.html apps/perac-desktop/src
git commit -m "feat: build Tauri desktop shell, Overview, and Catalogue views"
```

---

### Task 4: Routing & Ollama Evals View + Usage & Pruning View

**Files:**
- Create: `apps/perac-desktop/src/views/RoutingEvals.tsx`
- Create: `apps/perac-desktop/src/views/UsagePrune.tsx`
- Modify: `apps/perac-desktop/src/App.tsx` (wire all 4 navigation tabs)
- Test: `apps/perac-desktop/src/views/views.test.ts`

**Interfaces:**
- Consumes: `api.ts` wrappers for `list_ollama_models`, `run_route`, `run_eval`, `override_eval_verdict`, `get_usage_and_prune`, `apply_prune`, `sync_harnesses`
- Produces:
  - `RoutingEvals` view: Ollama connection status + model dropdown (with Retry when offline), **Run Lexical Route** & **Run Ollama Route** showing accuracy %, failed prompts, and confusion pairs; **Run Eval + Judge** showing baseline vs. with-asset outputs side-by-side, per-criterion judge table, and 1-click **Override Verdict** (`keep` / `narrow` / `remove`)
  - `UsagePrune` view: `--days` / `--stale` controls, usage table (hits, first/last used, unsupported harness notice), dead-weight badges, prune scorecard (`keep` / `narrow` / `deprecate`), and **Deprecate & Re-Sync** action

- [ ] **Step 1: Write failing tests in `apps/perac-desktop/src/views/views.test.ts`**

Test Ollama offline error state formatting (no unhandled rejections), confusion-pair sorting, and prune verdict grouping (`keep` / `narrow` / `deprecate`).

- [ ] **Step 2: Run test to verify it fails**

Run: `pnpm --dir apps/perac-desktop test`
Expected: FAIL

- [ ] **Step 3: Implement `RoutingEvals.tsx`, `UsagePrune.tsx`, and wire tabs in `App.tsx`**

Ensure running an Ollama route or eval disables duplicate triggers, displays a non-blocking spinner, and gracefully surfaces offline/model-not-pulled remediation hints (`ollama serve`, `ollama pull <model>`).

- [ ] **Step 4: Run frontend tests and production build**

Run: `pnpm --dir apps/perac-desktop test && pnpm --dir apps/perac-desktop build`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add apps/perac-desktop/src
git commit -m "feat: add Routing & Ollama Evals and Usage & Pruning desktop views"
```

---

### Task 5: Desktop CI Integration & End-to-End Build Verification

**Files:**
- Modify: `.github/workflows/ci.yml` (add frontend test/build job and Tauri Rust `cargo clippy` / `cargo test` checks)
- Modify: `README.md` (document desktop app dev/build commands alongside `perac` CLI)

**Interfaces:**
- Consumes: Complete Rust workspace (`perac-core`, `perac-cli`, `perac-desktop`) and Vite frontend bundle
- Produces: Verified local Tauri build + CI pipeline covering both CLI and desktop crates

- [ ] **Step 1: Update `.github/workflows/ci.yml` and `README.md`**

Add a `desktop` CI job installing Linux Tauri system libraries (`libwebkit2gtk-4.1-dev`, `libappindicator3-dev`, `librsvg2-dev`), running `pnpm --dir apps/perac-desktop install --frozen-lockfile`, `pnpm --dir apps/perac-desktop test`, `pnpm --dir apps/perac-desktop build`, and `cargo check -p perac-desktop`.

- [ ] **Step 2: Run full workspace verification locally**

Run:
```bash
pnpm --dir apps/perac-desktop test
pnpm --dir apps/perac-desktop build
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Expected: All commands exit 0 with 0 warnings and 0 failures.

- [ ] **Step 3: Commit**

```bash
git add .github/workflows/ci.yml README.md
git commit -m "ci: add desktop frontend and Tauri build verification"
```
