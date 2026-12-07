# PerAc Rust Core, CLI & Embedded MCP Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the zero-Node Rust engine (`perac-core`), 10-verb CLI (`perac`), embedded stdio MCP server (`perac mcp`), and starter workspace template (`templates/starter/`) supporting Claude, Codex, Cursor, and Gemini plus Ollama-backed automated routing and LLM-as-judge evals.

**Architecture:** One Cargo workspace separates pure domain logic (`crates/perac-core`) from CLI argument parsing and presentation (`crates/perac-cli`). Every subsystem (workspace parsing, checks, token budgeting, 4-harness sync/doctor, transcript usage/pruning, Ollama routing/evals, stdio MCP) lives in `perac-core` behind explicit Rust types so the future Tauri desktop app (`2026-12-07-perac-tauri-desktop.md`) calls the exact same functions with zero duplication.

**Tech Stack:** Rust 2024 edition (`rustc >= 1.85`), `clap` (derive), `serde` / `serde_json` / `toml`, `ureq` (sync HTTP for Ollama), `sha2`, `regex`, `walkdir`, `chrono`, `thiserror`, `tempfile` (dev-dependency).

**Spec:** `docs/vision.md`

## Global Constraints

- **Runtime dependency floor:** Zero Node.js or Bun runtime required to run `perac` CLI or `perac mcp`.
- **Rust toolchain:** Rust 2024 edition (`rustc >= 1.85`), single Cargo workspace with `perac-core` as the sole owner of domain logic.
- **Cross-platform:** Must work identically on Windows (junctions/file symlinks/fallback copy tracking, forward-slash normalized workspace paths), macOS, and Linux.
- **Safety:** Never mutate harness files or `INDEX.md` without `--apply` (dry-run by default), always create timestamped `.bak-*` backups before replacing existing files, never emit machine-specific absolute paths in portable outputs, and confine all asset reads inside the configured workspace root.
- **Local-first AI execution:** Model-backed routing, eval execution, and LLM-as-judge grading run against Ollama (`http://127.0.0.1:11434` default, configurable via `OLLAMA_HOST` or `--ollama-url`) through an `LlmProvider` trait.
- **Tool vs. data separation:** `perac` operates on any configured workspace directory (`--workspace <path>` -> `PERAC_WORKSPACE` -> `~/.perac`), with no mandatory skill pipeline-chain rule.

## Review Focus

- **Windows symlink/junction normalization & unprivileged fallback:** Readlink targets on Windows may contain `\\?\` prefixes or trailing backslashes, and unprivileged file symlinks can fail with `EPERM`/`ERROR_PRIVILEGE_NOT_HELD`; `link_state` and `sync` must normalize paths cleanly and surface actionable errors without panicking (pinned in Task 4).
- **Codex escaped JSON arguments & mixed-age transcript files:** A recently touched transcript containing both an old call and a recent call must exclude the old call under `--days`, and Codex backslash-escaped `"arguments":"{\"skill\":\"x\"}"` lines must parse identically to Claude tool calls (pinned in Task 5).
- **Ollama unreachable, unpulled model, or malformed judge output:** Connection refused, HTTP 404 model-not-found, or non-JSON judge replies must return structured actionable errors and never write partial `evals/results/*.md` files (pinned in Task 6).
- **MCP path confinement & YAML/Markdown edge cases:** `read_asset` must reject `../`, absolute paths, and symlink escapes outside the workspace root; `INDEX.md` escaped pipes (`\|`) and Cursor descriptions containing `: ` must round-trip cleanly (pinned in Tasks 1, 4, and 7).
- **Dry-run safety & timestamped backup preservation:** `sync`, `doctor --fix`, and `prune` without `--apply` must leave the filesystem untouched; with `--apply`, replacing an existing config or local copy must write a `.bak-*` backup first (pinned in Tasks 4 and 8).

---

## File Structure

```text
Cargo.toml                                # Workspace manifest (members: crates/perac-core, crates/perac-cli)
crates/perac-core/
  Cargo.toml
  src/
    lib.rs                                # Public crate exports & PeracError
    workspace.rs                          # Workspace root resolution, frontmatter parser, path confinement
    index.rs                              # INDEX.md table parser, renderer, status updater
    catalog.rs                            # Asset types, discovery, descriptions, name validation
    profiles.rs                           # Profile JSON loader & selector (`*` expansion, unknown checks)
    checks.rs                             # All workspace validation rules -> CheckReport
    text.rs                               # Tokenization, Jaccard similarity, 4-char token estimate, duration parser
    budget.rs                             # Per-asset/per-profile context cost & collision detection
    link_state.rs                         # Tree hashing & link classification (linked/missing/dangling/foreign/copy/drifted/orphan)
    harness.rs                            # HarnessAdapter trait + Claude, Codex, Cursor (.mdc), Gemini adapters
    sync.rs                               # Dry-run/apply linking, Cursor .mdc rendering, MCP JSON/TOML registration
    doctor.rs                             # 4-harness health audit, git hook check, mechanical --fix --apply repairs
    usage.rs                              # Streaming JSONL transcript scanner (Claude, Codex, Cursor/Gemini explicit status)
    prune.rs                              # Usage + eval evidence + budget scorecard (keep/narrow/deprecate)
    provider.rs                           # LlmProvider trait + OllamaProvider (/api/tags, /api/generate)
    route.rs                              # evals/routes/*.md parser, lexical router, Ollama model router, confusion matrix
    evals.rs                              # evals/tasks & results parser, Ollama baseline/with-asset runner, LLM judge, human override
    mcp.rs                                # Stdio JSON-RPC 2.0 MCP server (5 read-only tools)
crates/perac-cli/
  Cargo.toml
  src/
    main.rs                               # clap CLI wiring all 10 verbs + --workspace + --json
templates/starter/                        # Optional starter workspace migrated from existing skills/, agents/, profiles/, evals/
.github/workflows/ci.yml                  # cargo fmt --check, cargo clippy, cargo test
```

---

### Task 1: Cargo Workspace, Starter Template & Workspace Data Model

**Files:**
- Create: `Cargo.toml`
- Create: `crates/perac-core/Cargo.toml`
- Create: `crates/perac-core/src/lib.rs`
- Create: `crates/perac-core/src/workspace.rs`
- Create: `crates/perac-core/src/index.rs`
- Create: `crates/perac-core/src/catalog.rs`
- Create: `crates/perac-core/src/profiles.rs`
- Create: `templates/starter/` (copy existing `skills/`, `agents/`, `profiles/`, `evals/`, `INDEX.md`, removing `pipeline: none` waivers and `mcp/perac` entry)
- Test: `crates/perac-core/tests/workspace_model.rs`

**Interfaces:**
- Consumes: none (foundation task)
- Produces:
  - `Workspace::open(root: PathBuf) -> Result<Workspace, PeracError>`
  - `Workspace::resolve_default(explicit: Option<PathBuf>) -> PathBuf` (`explicit` -> `PERAC_WORKSPACE` -> `~/.perac`)
  - `Workspace::confine(&self, rel: &str) -> Result<PathBuf, PeracError>`
  - `parse_frontmatter(text: &str) -> Option<BTreeMap<String, String>>`
  - `AssetType` enum (`Skill`, `Agent`, `Mcp`, `Plugin`), `Status` enum (`Active`, `Trial`, `Deprecated`), `IndexRow`, `Asset`
  - `IndexTable::load(&Workspace) -> Result<IndexTable, PeracError>`, `IndexTable::render(&self) -> String`, `IndexTable::set_status(&mut self, asset_path: &str, status: Status) -> Result<bool, PeracError>`
  - `Catalog::assets(&Workspace) -> Vec<Asset>`, `Catalog::exists(&Workspace, AssetType, &str) -> bool`
  - `Profile::load(&Workspace, &str) -> Result<Profile, PeracError>`, `Profile::select(&self, &Workspace, AssetType) -> Vec<String>`, `Profile::unknown_entries(&self, &Workspace) -> Vec<String>`

- [ ] **Step 1: Scaffold Cargo workspace and copy starter template**

Create root `Cargo.toml` (`edition = "2024"`, members `crates/perac-core`, `crates/perac-cli`), `crates/perac-core/Cargo.toml` with dependencies (`serde`, `serde_json`, `toml`, `thiserror`, `sha2`, `regex`, `walkdir`, `chrono`, `ureq`), and populate `templates/starter/` from the current workspace assets (excluding `mcp/perac`).

- [ ] **Step 2: Write the failing tests in `crates/perac-core/tests/workspace_model.rs`**

```rust
#[test]
fn frontmatter_and_index_escaped_pipes_roundtrip() {
    let fm = parse_frontmatter("---\nname: demo\ndescription: \"Use when a | b\"\n---\n# Body\n").unwrap();
    assert_eq!(fm["name"], "demo");
    assert_eq!(fm["description"], "Use when a | b");

    let md = "| Type | Name | Path | What it's for | Harnesses | Status |\n| --- | --- | --- | --- | --- | --- |\n| skill | demo | skills/demo | Use when a \\| b | claude, cursor | active |\n";
    let table = IndexTable::parse(md);
    assert_eq!(table.rows.len(), 1);
    assert_eq!(table.rows[0].description, "Use when a | b");
    assert_eq!(table.rows[0].status, Status::Active);
    let rendered = table.render();
    assert_eq!(IndexTable::parse(&rendered).rows, table.rows);
}

#[test]
fn confine_rejects_traversal_and_absolute_paths() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(dir.path().to_path_buf()).unwrap();
    assert!(ws.confine("../secret.txt").is_err());
    assert!(ws.confine("/etc/passwd").is_err());
    assert!(ws.confine("skills/demo/SKILL.md").is_ok());
}

#[test]
fn profile_select_expands_wildcard_and_flags_unknowns() {
    // Fixture workspace with 1 skill "alpha", profile selecting ["*"] and invalid profile selecting ["ghost"]
    // Assert wildcard returns ["alpha"] and invalid profile returns 1 unknown entry
}
```

- [ ] **Step 3: Run test to verify it fails**

Run: `cargo test -p perac-core --test workspace_model`
Expected: FAIL (unimplemented modules/functions)

- [ ] **Step 4: Implement `workspace.rs`, `index.rs`, `catalog.rs`, `profiles.rs`, and `lib.rs`**

- `parse_frontmatter`: parse leading `---\r?\n...\r?\n---` flat `key: value` pairs, stripping matching quotes.
- `Workspace::confine`: reject empty paths, leading `-`, `Component::ParentDir`, `Component::RootDir`, `Component::Prefix`; verify resolved path starts with canonical workspace root.
- `IndexTable`: split cells on unescaped `|`, unescape `\|`, default missing `Status` to `Active`, preserve non-table prose on `render()`.
- `Catalog`: skip entries prefixed with `_` or `.` and `README.md`; validate names against `^[a-z0-9][a-z0-9-]*$`.
- `Profile`: deserialize `{ description, skills, agents, mcp }`, expand `"*"`, report unknown names.

- [ ] **Step 5: Run tests to verify pass**

Run: `cargo test -p perac-core --test workspace_model`
Expected: PASS (all tests green)

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml crates/perac-core templates/starter
git commit -m "feat: scaffold Rust workspace, starter template, and workspace data model"
```

---

### Task 2: Workspace Validation Engine (`checks`)

**Files:**
- Create: `crates/perac-core/src/checks.rs`
- Modify: `crates/perac-core/src/lib.rs` (export `checks`)
- Test: `crates/perac-core/tests/checks.rs`

**Interfaces:**
- Consumes: `Workspace`, `Catalog`, `IndexTable`, `Profile`, `parse_frontmatter`, `HARNESS_NAMES` (`["claude", "codex", "cursor", "gemini"]`)
- Produces:
  - `Severity` enum (`Problem`, `Warning`, `Note`)
  - `Finding { pub rule: String, pub severity: Severity, pub message: String }`
  - `CheckReport { pub assets: usize, pub problems: Vec<String>, pub warnings: Vec<String>, pub notes: Vec<String>, pub details: Vec<Finding> }`
  - `checks::run(ws: &Workspace) -> CheckReport`

- [ ] **Step 1: Write the failing tests in `crates/perac-core/tests/checks.rs`**

```rust
#[test]
fn starter_workspace_passes_all_rules() {
    let ws = Workspace::open(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/starter")).unwrap();
    let report = checks::run(&ws);
    assert!(report.problems.is_empty(), "unexpected problems: {:?}", report.problems);
    assert!(report.assets > 0);
}

#[test]
fn check_catches_dangling_index_row_bad_harness_secret_and_machine_path() {
    // Temp workspace with:
    // 1. INDEX.md row for skills/ghost (missing on disk)
    // 2. INDEX.md row with harness "bogus"
    // 3. Skill missing "Use when" prefix and containing a fake credential + a hardcoded home-dir path constructed at runtime (e.g. format!("/{}/alice/repo", "Users"))
    // 4. Eval task referencing "bogus/demo"
    // Assert problems contain rule tags: "index", "harnesses", "skills", "secrets", "machine paths", "eval tasks"
}

#[test]
fn check_does_not_require_pipeline_chain() {
    // Standalone skill with valid frontmatter, INDEX row, and `evals: none` (NO pipeline field or "Next in the pipeline")
    // Assert report.problems is empty
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p perac-core --test checks`
Expected: FAIL (`checks` module missing)

- [ ] **Step 3: Implement `checks::run(ws: &Workspace) -> CheckReport` in `crates/perac-core/src/checks.rs`**

Implement rules: `skills` (`SKILL.md`, frontmatter, name match, `Use when`, `INDEX.md` description match, >1024 warning), `agents`, `mcp`, `plugins`, `index` (every `skills/`/`agents/`/`mcp/`/`plugins/` row target exists on disk), `harnesses` (`claude`/`codex`/`cursor`/`gemini` or `—`), `status` (valid status, no deprecated asset in profiles), `profiles`, `eval tasks` (strict `skills/<name>` or `agents/<name>`, `## Prompt`, `## Pass criteria`), `eval evidence` (results have `model:`/`harness:`, tasks without results as notes), `eval coverage` (task, result, or `evals: none`), `cross-references`, `secrets`, `machine paths`, `local overrides` (`*.local.json`), `env files` (`.env`, `.env.local`). Deliberately omit any pipeline-chain rule.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p perac-core --test checks`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/perac-core/src/checks.rs crates/perac-core/src/lib.rs crates/perac-core/tests/checks.rs
git commit -m "feat: implement workspace validation rules in perac-core"
```

---

### Task 3: Text Utilities, Context Budget & Overlap Detection

**Files:**
- Create: `crates/perac-core/src/text.rs`
- Create: `crates/perac-core/src/budget.rs`
- Modify: `crates/perac-core/src/lib.rs` (export `text`, `budget`)
- Test: `crates/perac-core/tests/budget.rs`

**Interfaces:**
- Consumes: `Workspace`, `Catalog`, `IndexTable`, `Profile`, `AssetType`, `Status`
- Produces:
  - `text::token_set(input: &str) -> BTreeSet<String>` (lowercase, drop stop words & len < 3, plural fold)
  - `text::jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64`
  - `text::estimate_tokens(input: &str) -> usize` (`ceil(chars / 4.0)`)
  - `text::parse_duration_days(input: &str) -> Result<u64, PeracError>` (`0`, `30`, `30d`, `12w`, `6m`, `1y`)
  - `BudgetItem { pub path: String, pub asset_type: AssetType, pub name: String, pub tokens: usize, pub status: Status, pub description: String }`
  - `Collision { pub a: String, pub b: String, pub similarity: f64 }`
  - `ProfileBudget { pub profile: String, pub assets: usize, pub tokens: usize }`
  - `budget::measure(ws: &Workspace) -> Vec<BudgetItem>`
  - `budget::for_profile(ws: &Workspace, items: &[BudgetItem], profile: &str) -> Result<Vec<BudgetItem>, PeracError>` (keyed by `(AssetType, name)`)
  - `budget::collisions(items: &[BudgetItem], threshold: f64) -> Vec<Collision>`
  - `budget::by_profile(ws: &Workspace, items: &[BudgetItem]) -> Vec<ProfileBudget>`

- [ ] **Step 1: Write the failing tests in `crates/perac-core/tests/budget.rs`**

```rust
#[test]
fn profile_filtering_distinguishes_skill_and_agent_with_same_name() {
    // Temp workspace with both skills/audit and agents/audit, profile selecting only skills: ["audit"]
    // Assert for_profile returns ONLY skills/audit (len == 1, asset_type == Skill)
}

#[test]
fn collisions_and_duration_parsing_work() {
    assert_eq!(text::parse_duration_days("90d").unwrap(), 90);
    assert_eq!(text::parse_duration_days("2w").unwrap(), 14);
    assert!(text::parse_duration_days("abc").is_err());
    // Two near-identical descriptions >= 0.5 Jaccard -> 1 collision; distinct description -> 0
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p perac-core --test budget`
Expected: FAIL

- [ ] **Step 3: Implement `text.rs` and `budget.rs`**

Key `for_profile` strictly by `(AssetType, String)` pairs; exclude `Status::Deprecated` from carried totals and `by_profile`.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p perac-core --test budget`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/perac-core/src/text.rs crates/perac-core/src/budget.rs crates/perac-core/src/lib.rs crates/perac-core/tests/budget.rs
git commit -m "feat: add text metrics, token budget, and overlap detection"
```

---

### Task 4: First-Class Harness Adapters (`claude`, `codex`, `cursor`, `gemini`), Sync & Doctor

**Files:**
- Create: `crates/perac-core/src/link_state.rs`
- Create: `crates/perac-core/src/harness.rs`
- Create: `crates/perac-core/src/sync.rs`
- Create: `crates/perac-core/src/doctor.rs`
- Modify: `crates/perac-core/src/lib.rs`
- Test: `crates/perac-core/tests/harness_sync_doctor.rs`

**Interfaces:**
- Consumes: `Workspace`, `Catalog`, `IndexTable`, `Profile`, `Status`, `AssetType`
- Produces:
  - `HarnessKind` enum (`Claude`, `Codex`, `Cursor`, `Gemini`), `HARNESS_NAMES: &[&str]`
  - `LinkStatus` enum (`Linked`, `Missing`, `Dangling`, `Foreign`, `Copy { drifted: bool }`, `Orphan`)
  - `HarnessAdapter` trait: `kind()`, `default_root()`, `asset_dest(base, AssetType, name, colliding)`, `mcp_config_path(base)`, `render_cursor_mdc(asset)` (for Cursor), `inspect_asset(...)`, `sync_asset(...)`, `register_mcp(...)`
  - `sync::plan_and_apply(ws: &Workspace, opts: SyncOptions) -> Result<SyncReport, PeracError>` (`apply: false` = dry-run)
  - `doctor::audit(ws: &Workspace, opts: DoctorOptions) -> Result<DoctorReport, PeracError>` (includes `per_harness: Vec<HarnessHealth>`, `repairs`, `hook_enabled`, `warnings`, `errors`; `fix && apply` repairs dangling links, identical copies, drifted Cursor `.mdc` with `.bak-<timestamp>` backups)

- [ ] **Step 1: Write the failing tests in `crates/perac-core/tests/harness_sync_doctor.rs`**

```rust
#[test]
fn dry_run_sync_never_mutates_harness_directory() {
    // Run sync::plan_and_apply with apply: false across all 4 harness tempdir overrides
    // Assert all 4 target directories remain completely empty
}

#[test]
fn sync_and_doctor_work_across_claude_codex_cursor_and_gemini() {
    // 1. Run sync with apply: true into 4 tempdirs (including a skill whose description has ": ")
    // 2. Assert Claude/Codex/Gemini have linked assets and Cursor has `.mdc` with JSON-quoted YAML description
    // 3. Run doctor::audit -> 0 errors, 0 missing, 0 drifted, 0 orphan
    // 4. Modify Cursor `.mdc` content -> doctor reports drifted == 1; doctor with fix+apply creates `.bak-*` and restores clean state
    // 5. Add a dangling symlink inside Claude skills/ pointing into ws.root() -> doctor reports orphan == 1
}

#[test]
fn windows_path_normalization_strips_verbatim_prefix_and_trailing_sep() {
    // Test link_state::normalize_link_target on r"\\?\C:\repo\skills\a\" vs r"C:\repo\skills\a"
    // Assert both normalize identically and classify inside workspace root
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p perac-core --test harness_sync_doctor`
Expected: FAIL

- [ ] **Step 3: Implement `link_state.rs`, `harness.rs`, `sync.rs`, and `doctor.rs`**

- On Windows, use `junction` (or directory symlink) for directories and file symlink with actionable privilege error if Developer Mode is off; normalize `\\?\` verbatim prefixes in `link_state.rs`.
- Cursor adapter renders deterministic `.mdc` frontmatter (`description: "<json-escaped>"`, `globs:`, `alwaysApply: false`), compares SHA-256 against rendered expected bytes for `Copy { drifted }`, and disambiguates `agent-<name>.mdc` vs `<name>.mdc`.
- MCP registration: update JSON `mcpServers` for Claude (`~/.claude.json`), Cursor (`~/.cursor/mcp.json`), Gemini (`~/.gemini/settings.json`), and TOML `[mcp_servers.<name>]` for Codex (`~/.codex/config.toml`) using `toml`, always writing a timestamped `.bak-*` backup before modifying an existing file.
- Skip `Status::Deprecated` assets during sync and warn in `doctor` if a deprecated asset is still linked.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p perac-core --test harness_sync_doctor`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/perac-core/src/link_state.rs crates/perac-core/src/harness.rs crates/perac-core/src/sync.rs crates/perac-core/src/doctor.rs crates/perac-core/src/lib.rs crates/perac-core/tests/harness_sync_doctor.rs
git commit -m "feat: add 4 first-class harness adapters, sync, and doctor"
```

---

### Task 5: Transcript Usage Scanner & Prune Scorecard (`usage`, `prune`)

**Files:**
- Create: `crates/perac-core/src/usage.rs`
- Create: `crates/perac-core/src/prune.rs`
- Modify: `crates/perac-core/src/lib.rs`
- Test: `crates/perac-core/tests/usage_prune.rs`

**Interfaces:**
- Consumes: `Workspace`, `Catalog`, `IndexTable`, `text::parse_duration_days`, `HarnessKind`
- Produces:
  - `UsageRow { pub asset_type: AssetType, pub name: String, pub count: u64, pub first_ms: i64, pub last_ms: i64 }`
  - `UsageScan { pub files: usize, pub lines: usize, pub rows: Vec<UsageRow>, pub unsupported_sources: Vec<String> }`
  - `usage::scan(ws: &Workspace, opts: UsageOptions) -> UsageScan` (`days`, `source`, `roots` override)
  - `PruneVerdict` enum (`Keep`, `Narrow`, `Deprecate`)
  - `PruneCard { pub path: String, pub asset_type: AssetType, pub name: String, pub status: Status, pub hits: u64, pub last: Option<String>, pub verdict: PruneVerdict, pub reason: String }`
  - `prune::scorecard(ws: &Workspace, scan: &UsageScan, stale_days: u64) -> Vec<PruneCard>`
  - `prune::apply(ws: &Workspace, cards: &[PruneCard]) -> Result<Vec<String>, PeracError>` (marks `Deprecate` rows deprecated in `INDEX.md`)

- [ ] **Step 1: Write the failing tests in `crates/perac-core/tests/usage_prune.rs`**

```rust
#[test]
fn scan_parses_claude_and_codex_escaped_json_and_enforces_per_line_days_cutoff() {
    // Fixture with:
    // - Claude tool_use {"skill":"simplify"} with today timestamp
    // - Same file containing old 2020-01-01 tool_use {"skill":"release-notes"} (proving mtime-only is insufficient)
    // - Codex function_call with escaped arguments "{\"skill\":\"code-review\"}" and "{\"subagent_type\":\"asset-auditor\"}"
    // - Prose mention outside tool_use (must be ignored)
    // Assert days=1 excludes release-notes, includes simplify; days=0 includes Claude + Codex skill & agent
}

#[test]
fn scan_handles_skill_and_agent_with_identical_name_without_shadowing() {
    // Temp workspace with skills/audit and agents/audit; fixture invokes both
    // Assert rows contain both (Skill, "audit") and (Agent, "audit")
}

#[test]
fn prune_scorecard_is_read_only_until_apply() {
    // Verify scorecard recommends Deprecate for unused active asset without evals, and INDEX.md only changes on prune::apply
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p perac-core --test usage_prune`
Expected: FAIL

- [ ] **Step 3: Implement `usage.rs` and `prune.rs`**

Stream files line-by-line with `BufReader` (pre-filtering byte needles `"skill"`, `\"skill\"`, `subagent_type`, `Skill(` before `serde_json::from_slice`), keep separate `HashSet<String>` for skills vs. agents, skip files with `mtime < cutoff` AND lines with `timestamp < cutoff`, and report Cursor/Gemini in `unsupported_sources` when no transcript log format exists.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p perac-core --test usage_prune`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/perac-core/src/usage.rs crates/perac-core/src/prune.rs crates/perac-core/src/lib.rs crates/perac-core/tests/usage_prune.rs
git commit -m "feat: add streaming transcript usage scanner and prune scorecard"
```

---

### Task 6: Ollama `LlmProvider` Trait, Automated Routing & LLM-as-Judge Eval Runner

**Files:**
- Create: `crates/perac-core/src/provider.rs`
- Create: `crates/perac-core/src/route.rs`
- Create: `crates/perac-core/src/evals.rs`
- Modify: `crates/perac-core/src/lib.rs`
- Test: `crates/perac-core/tests/route_evals.rs`

**Interfaces:**
- Consumes: `Workspace`, `Catalog`, `IndexTable`, `text::token_set`, `text::jaccard`
- Produces:
  - `GenerateRequest { pub model: String, pub system: Option<String>, pub prompt: String, pub json_mode: bool, pub timeout_secs: u64 }`
  - `LlmProvider` trait: `name(&self) -> &str`, `list_models(&self) -> Result<Vec<String>, PeracError>`, `generate(&self, req: &GenerateRequest) -> Result<String, PeracError>`
  - `OllamaProvider::new(base_url: Option<String>) -> Self` (defaults `OLLAMA_HOST` -> `http://127.0.0.1:11434`, calls `/api/tags` and `/api/generate` with `stream: false`)
  - `route::load_cases(ws: &Workspace) -> RouteSuite`
  - `route::run_lexical(ws: &Workspace, suite: &RouteSuite) -> RouteReport`
  - `route::run_model(ws: &Workspace, suite: &RouteSuite, provider: &dyn LlmProvider, model: &str, timeout_secs: u64) -> Result<RouteReport, PeracError>`
  - `evals::load_tasks(ws: &Workspace) -> EvalTaskSet`
  - `evals::run_and_judge(ws: &Workspace, task_name: &str, provider: &dyn LlmProvider, opts: EvalRunOptions) -> Result<EvalRunResult, PeracError>` (runs baseline + with-asset, calls judge with `json_mode: true`, writes `evals/results/<task>-<date>.md` only on valid judge JSON)
  - `evals::override_verdict(ws: &Workspace, result_file: &str, verdict: EvalVerdict, note: Option<&str>) -> Result<PathBuf, PeracError>`

- [ ] **Step 1: Write the failing tests in `crates/perac-core/tests/route_evals.rs`**

```rust
struct StubProvider { /* scripted responses or errors */ }

#[test]
fn route_runs_offline_and_via_provider_and_computes_confusion_pairs() {
    // Load starter evals/routes/core.md; assert lexical routing succeeds and model routing parses JSON mapping
}

#[test]
fn eval_run_and_judge_writes_result_file_and_supports_human_override() {
    // StubProvider returns baseline output, with-asset output, and structured judge JSON
    // Assert evals/results/<task>-<date>.md is written with model, judge, verdict, criteria breakdown
    // Call evals::override_verdict(..., EvalVerdict::Narrow, Some("too broad"))
    // Assert result file records human override while preserving judge audit trail
}

#[test]
fn ollama_unreachable_or_malformed_judge_json_writes_no_partial_result() {
    // StubProvider returning invalid JSON for judge AND real OllamaProvider pointing at closed local port
    // Assert descriptive PeracError mentioning Ollama/JSON and 0 files created under evals/results/
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p perac-core --test route_evals`
Expected: FAIL

- [ ] **Step 3: Implement `provider.rs`, `route.rs`, and `evals.rs`**

- `OllamaProvider`: map HTTP 404 to `model "<name>" not pulled — run: ollama pull <name>`, map connection failure to `cannot reach Ollama at <url> — start it with: ollama serve`.
- Judge prompt requests strict JSON schema: `{"criteria":[{"criterion":"...","baseline":"pass|fail","with_asset":"pass|fail","note":"..."}],"verdict":"keep|narrow|remove","summary":"..."}`. Parse and validate before writing `evals/results/<task>-<date>.md` atomically.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p perac-core --test route_evals`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/perac-core/src/provider.rs crates/perac-core/src/route.rs crates/perac-core/src/evals.rs crates/perac-core/src/lib.rs crates/perac-core/tests/route_evals.rs
git commit -m "feat: add Ollama provider, routing runner, and LLM-as-judge evals"
```

---

### Task 7: Embedded Read-Only Stdio MCP Server (`perac mcp`)

**Files:**
- Create: `crates/perac-core/src/mcp.rs`
- Modify: `crates/perac-core/src/lib.rs` (export `mcp`)
- Test: `crates/perac-core/tests/mcp.rs`

**Interfaces:**
- Consumes: `Workspace`, `Catalog`, `budget`, `checks`, `text`
- Produces:
  - `mcp::serve_stdio(ws: &Workspace, reader: impl BufRead, writer: impl Write) -> Result<(), PeracError>`
  - Tools exposed over JSON-RPC 2.0 (`protocolVersion: "2025-06-18"`): `find_asset`, `read_asset`, `asset_budget`, `asset_changelog`, `check_workspace`

- [ ] **Step 1: Write the failing tests in `crates/perac-core/tests/mcp.rs`**

```rust
#[test]
fn mcp_handshake_lists_five_readonly_tools_and_enforces_path_confinement() {
    // Feed initialize + notifications/initialized + tools/list + tools/call(check_workspace) + tools/call(read_asset "../Cargo.toml")
    // into mcp::serve_stdio using Cursor<Vec<u8>>
    // Assert:
    // - tools/list returns exact 5 tools with non-empty descriptions
    // - check_workspace returns valid JSON summary
    // - read_asset with "../Cargo.toml" returns isError: true without reading outside workspace
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p perac-core --test mcp`
Expected: FAIL

- [ ] **Step 3: Implement `crates/perac-core/src/mcp.rs`**

Handle newline-delimited JSON-RPC 2.0 requests (`initialize`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`), validate asset paths strictly through `ws.confine()`, run `git log` for `asset_changelog` with `--` argument separator (blocking leading-dash flag injection), and return JSON-RPC errors or `isError: true` cleanly without panicking on malformed input.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p perac-core --test mcp`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/perac-core/src/mcp.rs crates/perac-core/src/lib.rs crates/perac-core/tests/mcp.rs
git commit -m "feat: add embedded read-only stdio MCP server in perac-core"
```

---

### Task 8: `perac` CLI Binary (10 Verbs), Legacy Node Removal & CI Update

**Files:**
- Create: `crates/perac-cli/Cargo.toml`
- Create: `crates/perac-cli/src/main.rs`
- Test: `crates/perac-cli/tests/cli.rs`
- Remove (after CLI parity tests pass): `bin/perac`, `scripts/`, `mcp/perac/`, `.nvmrc`, top-level `skills/`, `agents/`, `profiles/`, `plugins/`, `evals/`, `INDEX.md`, `harness/` (now in `templates/starter/` or handled by Rust adapters)
- Modify: `.github/workflows/ci.yml`, `README.md`, `AGENTS.md`

**Interfaces:**
- Consumes: every public module in `perac-core`
- Produces: `perac` executable supporting `--workspace <path>`, `--json`, and subcommands:
  1. `init [--starter] [--target ...] [--profile ...] [--apply]`
  2. `sync [--target ...] [--profile ...] [--dest ...] [--apply] [--force]`
  3. `doctor [--target ...] [--dest ...] [--fix] [--apply]`
  4. `check [--quiet]`
  5. `budget [--profile ...] [--max <tokens>]`
  6. `route [--check] [--model <name>] [--ollama-url <url>] [--min <0..1>] [--timeout <secs>]`
  7. `eval [list | check | run <task> --model <name> [--judge <name>] [--ollama-url <url>] | override <result> --verdict <keep|narrow|remove>]`
  8. `usage [--days <n>] [--source <claude|codex|all>] [--unused] [--stale <dur>] [--deprecated] [--strict]`
  9. `prune [--stale <dur>] [--apply]`
  10. `mcp`

- [ ] **Step 1: Write the failing CLI integration tests in `crates/perac-cli/tests/cli.rs`**

```rust
#[test]
fn cli_init_starter_check_budget_sync_doctor_and_mcp_handshake() {
    // 1. Run `perac --workspace <tmp> init --starter` -> creates workspace from templates/starter
    // 2. Run `perac --workspace <tmp> check --json` -> exit 0, valid JSON with ok: true
    // 3. Run `perac --workspace <tmp> budget --profile build --max 800 --json` -> exit 0
    // 4. Run `perac --workspace <tmp> sync --target claude --dest <tmp_claude> --apply` -> exit 0
    // 5. Run `perac --workspace <tmp> doctor --target claude --dest <tmp_claude>` -> exit 0
    // 6. Run `perac --workspace <tmp> mcp` stdio handshake -> lists 5 tools
}

#[test]
fn cli_rejects_bad_flags_and_preserves_json_strict_exit_codes() {
    // Test invalid --timeout, invalid --min, invalid --stale -> exit 2
    // Test `perac usage --json` with empty transcripts -> valid JSON, exit 0
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p perac-cli --test cli`
Expected: FAIL

- [ ] **Step 3: Implement `crates/perac-cli/src/main.rs`**

Wire all 10 `clap` subcommands cleanly to `perac-core`, ensuring `--json` emits pure valid JSON on `stdout` (progress/errors on `stderr`) and exit codes match (`0` ok, `1` check/gate failure, `2` usage/argument error).

- [ ] **Step 4: Run full Rust test suite & clippy**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
Expected: PASS with 0 warnings

- [ ] **Step 5: Remove legacy Node scripts/assets and update CI, `README.md`, `AGENTS.md`**

Remove replaced Node files (`bin/perac`, `scripts/`, `mcp/perac/`, `.nvmrc`, legacy root asset folders now under `templates/starter/`), update `.github/workflows/ci.yml` to run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`, and update `README.md` / `AGENTS.md` to document the Rust workspace and `perac` binary.

- [ ] **Step 6: Verify clean workspace build & tests**

Run: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: PASS (exit 0)

- [ ] **Step 7: Commit**

```bash
git add -A
git commit -m "feat: ship Rust perac CLI, embedded MCP, and remove legacy Node scripts"
```
