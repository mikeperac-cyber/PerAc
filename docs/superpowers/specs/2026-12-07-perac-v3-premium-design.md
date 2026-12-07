# PerAc v3 — Self-Evolving, Self-Guiding Harness & Premium Ecosystem Spec

## Goal

Elevate PerAc from a working local-first harness manager (v2) into a **self-guiding, self-evolving agent harness** backed by a curated, verified starter ecosystem of skills, sub-agents, plugins, profiles, routing suites, and eval tasks, surfaced identically across the Rust CLI (`perac`), embedded stdio MCP server (`perac mcp`), and Tauri v2 desktop cockpit (`apps/perac-desktop`).

## Architecture Pillars

All domain logic lives exclusively in `crates/perac-core` (single source of truth, zero Node/Bun runtime dependency, dry-run by default, `.bak-*` backups, `Workspace::confine`).

### 1. Self-Guiding Engine (`crates/perac-core/src/guide.rs`)
- **`guide::diagnose(ws, opts) -> GuideReport`**:
  - Computes a deterministic **0–100 Workspace Health Score** across 5 weighted pillars (`Wiring` 25, `Hygiene` 25, `Budget & Routing` 20, `Eval Proof` 15, `Utilization` 15) with transparent per-pillar scores and deductions.
  - Emits a prioritized `Vec<GuidedAction>` (`Critical` | `High` | `Medium` | `Low`) with exact `perac ...` CLI commands, affected asset paths, and machine-actionable `GuidedActionKind` tags (`FixCheck`, `RepairHarnesses`, `SyncHarnesses`, `ResolveCollision`, `TuneDescription`, `GenerateEvalTask`, `RunEval`, `RunRoute`, `DeprecateUnused`).
- **`guide::recommend_for_task(ws, prompt, limit) -> TaskGuidance`**:
  - Scores all active skills, agents, and plugins against a natural-language task prompt.
  - Returns ranked recommendations with normalized confidence (`0.0..=1.0`), matched tokens, an **ambiguity warning** when top-2 scores are close (indicating overlapping triggers), and an ordered multi-step **workflow chain** when the task spans distinct engineering phases (e.g., frame -> design -> plan -> implement/test -> security/review -> release).

### 2. Self-Evolving Engine (`crates/perac-core/src/evolve.rs`)
- **`evolve::mine_gaps(ws, opts) -> GapReport`**:
  - Scans Claude/Codex transcripts for recurring user prompt clusters (`>= min_count`) that have low lexical coverage across existing active skills/agents, proposing concrete `SkillGap` candidates (`suggested_name`, `suggested_description`, `occurrences`, `sample_prompts`, `nearest_asset`).
- **`evolve::propose(ws, opts, provider) -> EvolutionPlan`**:
  - Analyzes collisions (`budget::collisions`), routing misses/confusions (`route::run_lexical`), missing eval tasks, and missing routing cases.
  - Produces typed `EvolutionProposal` items:
    - `RewriteDescription` (sharpen `Use when ...` trigger in frontmatter + `INDEX.md`, with simulated `before`/`after` lexical accuracy and collision count proof; works deterministically offline AND enriched via `LlmProvider` when `--model` is supplied)
    - `CreateEvalTask` (synthesizes valid `evals/tasks/<name>.md` from asset frontmatter & headings, offline or via `LlmProvider`)
    - `AddRouteCases` (synthesizes `- <prompt> -> skills/<name>` cases into `evals/routes/evolved.md`)
- **`evolve::apply(ws, proposals, apply) -> EvolutionApplyReport`**:
  - Dry-run unless `apply == true`.
  - Before mutating any file, captures an atomic rollback snapshot under `.perac-evolution/<id>.json` (storing previous file contents / existence flags for every touched relative path via `Workspace::confine`) and writes an audit record.
- **`evolve::history(ws) -> Vec<EvolutionRecord>`** & **`evolve::rollback(ws, id, apply) -> RollbackReport`**:
  - Lists applied evolutions newest-first and restores exact pre-evolution file contents (deleting newly created files, restoring modified files) when `apply == true`.

### 3. Multi-Provider LLM Support, Plugin Bundles & Scaffolding
- **`provider.rs`**: Retain `OllamaProvider` as default local-first provider; add `OpenAiCompatProvider` (`POST /v1/chat/completions`, `GET /v1/models`) supporting LM Studio, llama.cpp, vLLM, or OpenAI-compatible endpoints via `--provider openai-compat --api-url <url>` and `PERAC_API_KEY` env var (never stored in workspace files).
- **`plugins.rs`**: First-class `PluginBundle` discovery, validation, inspection (`plugins::list`, `plugins::get`), confined installation (`plugins::install_from_dir` with rollback on error), and plugin-scoped harness syncing (`sync::SyncOptions.plugin`).
- **`scaffold.rs`**: `scaffold::create_asset(ws, opts)` creates a 100% check-clean `skill`, `agent`, or `plugin`, updates `INDEX.md`, and optionally creates an initial eval task + route case.

### 4. Embedded MCP Server Expansion (`crates/perac-core/src/mcp.rs`)
Expand `perac mcp` from 5 to **7 read-only tools**:
- Existing: `find_asset`, `read_asset`, `asset_budget`, `asset_changelog`, `check_workspace`
- New self-guiding tools:
  - `guide_workspace` (returns Health Score + prioritized next actions)
  - `recommend_workflow` (`task: string`, `limit?: integer` — returns ranked skills/agents/plugins, confidence, ambiguity warnings, and suggested workflow chain)

### 5. CLI Expansion (`crates/perac-cli`)
Add 3 high-signal verbs alongside the 10 existing verbs (13 total, all supporting `--workspace` and `--json`):
- `perac guide [--task "<prompt>"] [--limit <n>]`
- `perac evolve [propose | apply | mine | history | rollback <id>] [--model <name>] [--provider <ollama|openai-compat>] [--api-url <url>] [--apply]`
- `perac new <skill|agent|plugin> <name> --description "Use when ..." [--harnesses ...] [--with-eval]`
- Plus `perac sync --plugin <name>` and `--provider` / `--api-url` on `route` & `eval`.

### 6. Curated Premium Starter Ecosystem (`templates/starter/`)
- **19 non-overlapping skills** (13 existing + `security-audit`, `test-architect`, `architecture-adr`, `migration-safe`, `incident-postmortem`, `skill-craft`)
- **3 sub-agents** (`asset-auditor`, `security-reviewer`, `evolution-coach`)
- **4 plugin bundles** (`build`, `quality-guard`, `architecture-ops`, `self-evolution`)
- **5 profiles** (`build`, `web`, `security`, `core-minimal`, `all`)
- **Full routing & eval suite**: routing cases covering all 22 skills+agents (`perac route --min 0.85` offline passes) and eval tasks for flagship skills (`perac check`, `perac eval check`, `perac budget` all pass with zero collisions).

### 7. Premium Tauri v2 Desktop Cockpit (`apps/perac-desktop`)
- **5 views + `Ctrl+K` / `Cmd+K` Command Palette + Settings Drawer:**
  1. **Overview & Health Cockpit:** SVG radial Health Score (`0–100`), 5-pillar score bars, Top Guided Next Actions with 1-click remediation, 4-harness cards, profile budget bars.
  2. **Guidance & Evolution Lab:** Interactive Smart Task Router / Workflow Advisor, Self-Evolution Proposal studio (before/after diffs + proven accuracy/collision deltas + 1-click Apply), Evolution History & 1-Click Rollback, and Transcript Prompt Gap Miner with 1-click Scaffold Skill.
  3. **Catalogue, Plugins & Profiles:** Plugin Bundles section with 1-click Sync Bundle, **+ New Asset** modal (with live token counter & real-time overlap preview), Import Skill, status & profile toggles, Open in Editor.
  4. **Routing & Evals:** Provider selector (`Ollama` / `OpenAI-compatible`), live model picker, routing + confusion pairs with jump to Evolution Lab, eval runner + judge breakdown + override.
  5. **Usage & Pruning:** Transcript usage, dead-weight alerts, stale-guarded Deprecate & Re-Sync.
- Plus fixes for all minor polish items from v2 (`healthyHarnesses` KPI parity, `Set` pending tracking, `aria-valuemax` clamp, `lastEvalOverride` sync, `UsagePrune` `finally` refresh & draft numeric input, `watcher.rs` relative path check & immediate tray refresh on settings change).
