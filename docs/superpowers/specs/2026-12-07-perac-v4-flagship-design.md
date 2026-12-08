# PerAc v4 Flagship — Design Specification

**Date:** 2026-12-07  
**Branch:** `feat/perac-v3-premium` (or follow-on `feat/perac-v4-flagship`)  
**Status:** Ready for User Approval (Builder Check passed & resolved)

---

## 1. Intent & Why

PerAc v3 established a fast, zero-Node Rust control plane for a solo developer's agent tooling across 4 harnesses (`claude`, `codex`, `cursor`, `gemini`) with validation, token budgeting, lexical/LLM routing, evals, health-score guidance, verified self-evolution with rollback, plugin bundles, scaffolding, an embedded stdio MCP server, and a Tauri v2 desktop cockpit.

To turn PerAc from a strong power-user utility into a breakout developer product, four concrete market gaps must be closed:

1. **Supply-chain security & safe importing:** Developers copy third-party `SKILL.md` files, plugins, and MCP configs from GitHub with zero static defense against prompt injection, invisible Unicode payloads, exfiltrating shell snippets, or unpinned MCP execution commands.
2. **Project context switching & wider harness reach:** Developers switch between multiple repos/stacks daily and increasingly run **OpenCode**, **Windsurf**, **Cline**, and **GitHub Copilot** alongside Claude, Codex, Cursor, and Gemini. Managing only one global workspace across 4 harnesses creates friction.
3. **Live-session impact (zero-bloat loading, deterministic guardrails, unified telemetry):** PerAc currently runs *before* or *after* a session. During live coding sessions, loading 20–50 skill descriptions upfront bloats context, unsafe shell commands lack deterministic pre-tool checks, and harnesses without readable transcripts (Cursor, Gemini, etc.) have no usage telemetry.
4. **Zero-friction distribution & shareability:** A market-ready developer tool needs reproducible cross-platform release binaries, one-line installers, portable workspace packs, health/routing trend visibility, and shareable workspace badges/reports.

**Product thesis:** *"One fast, zero-Node Rust control plane that keeps your AI coding agents fast, safe, and sharp across every repo and harness."*

---

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- **Static Security Firewall (`perac audit`):** Deterministic, zero-LLM Rust security scanner for skills, agents, plugins, and MCP manifests with a 0–100 Trust Score, severity-ranked findings, and integration into Health Score and quarantined imports.
- **Safe Import & Portable Packs (`perac import`, `perac pack`):** Quarantine-first import from local directories, `.perac-pack.json` bundles, or Git URLs with pre-install security audit, budget collision simulation, and routing delta preview before `--apply`.
- **8-Harness Matrix + Project Overlays (`perac project`, `perac.toml`) + Lazy Mode (`--mode lazy`):** Add OpenCode, Windsurf, Cline, and GitHub Copilot adapters; add repo-scoped `perac.toml` stack detection & overlay syncing; add optional zero-bloat `--mode lazy` sync backed by an on-demand MCP skill resolver (`resolve_skill`).
- **Live Runtime Guardrails & History Trends (`perac hooks`, `perac hook <event>`, `policies/guardrails.toml`, `.perac-history/`):** Deterministic `<35ms` pre-tool guardrail enforcement, prompt-submit skill hinting, post-tool unified telemetry merged into `perac usage`, and append-only health/routing/trust trend history rendered as sparklines in the Desktop cockpit.
- **Ship-Ready Distribution & Shareable Reports (`perac report`, release workflow, install scripts):** Cross-platform GitHub Release workflow (CLI + Tauri bundles + SHA-256 checksums), `install.sh` / `install.ps1`, and zero-path-leak SVG badge + Markdown workspace report generator.

### Non-Goals
- Hosted SaaS marketplace, cloud account auth, user ratings, or remote package registry server.
- Multi-user real-time collaboration or CRDT editing.
- Built-in markdown/code editor inside the Tauri app (editing continues to delegate to the external editor).
- LLM-based security scanning as a hard requirement (`perac audit` must remain 100% deterministic and offline).
- Kernel/container OS sandboxing (Docker/Bubblewrap runtime orchestration); guardrails operate deterministically at the harness hook policy layer.

### Anti-Goals (What would make v4 a failure even if it compiles)
- Breaking zero-Node runtime independence for `perac` CLI or `perac mcp`.
- Slowing down `perac hook pre-tool` above ~50ms on typical workspaces (hooks must feel instantaneous during live agent turns).
- Mutating harness settings, repo files, or workspaces without `--apply` (dry-run by default and `.bak-*` backups remain non-negotiable).
- Leaking machine-specific absolute paths or secrets into `.perac-pack.json`, `perac report`, or `.perac-history/`.
- Breaking backwards compatibility with existing v3 workspaces, `INDEX.md` format, `perac` CLI exit codes (`0` ok, `1` check/gate/runtime fail, `2` CLI usage error), or `--json` stdout purity.

---

## 3. Global Constraints

- **Single source of truth:** All domain logic lives in `crates/perac-core`. `crates/perac-cli` and `apps/perac-desktop/src-tauri` remain thin presentation/IPC layers.
- **Toolchain & offline reliability:** Rust `edition = "2024"` (`rustc >= 1.85`). All unit and integration tests must run 100% offline with zero live network dependency (remote git import tests use local bare `git` repos / `file://` URLs).
- **Cross-platform:** Full parity on Windows (PowerShell 5.1, junctions/symlinks/copy fallback, forward-slash normalized paths), macOS, and Linux.
- **Path confinement & hygiene:** All workspace file reads/writes must pass through `Workspace::confine`. External git/CLI invocations must guard against flag injection (`--`) and disable interactive prompts (`GIT_TERMINAL_PROMPT=0`).
- **Starter parity:** `templates/starter/` must pass `check`, `audit --min-score 90`, `route --min 0.85`, `eval check`, and `budget --profile build --max 800`.

---

## 4. Approaches Considered

1. **Approach A — Active Runtime & Zero-Bloat Proxy:** Focus exclusively on `--mode lazy` MCP loading, harness hooks (`UserPromptSubmit`, `PreToolUse`, `PostToolUse`), and live Desktop activity feed.
   - *Trade-off:* Strongest in-session stickiness, but hook coverage varies across harnesses and leaves supply-chain security, project switching, and distribution unsolved.
2. **Approach B — Supply-Chain Firewall & Universal Ecosystem:** Focus exclusively on `perac audit`, quarantined `perac import` / `perac pack`, `perac.toml` project overlays, and expanding from 4 to 8 harnesses.
   - *Trade-off:* Broadest immediate utility and trust value across every harness, but remains passive during live coding sessions.
3. **Approach C — PerAc v4 Flagship: Trust, Context, Runtime & Ship *(Selected)*:** Combine the highest-leverage core of A and B plus release packaging in 4 cohesive vertical slices where each slice reinforces the next (`import` runs `audit`; `project` activates `--mode lazy` and `guardrails`; `hooks` feed `usage` and `history`; `report` + release workflow make the product easy to install and share).
   - *Trade-off:* Larger milestone than A or B alone, mitigated by executing as 4 independently verifiable vertical slices that keep CI green after every slice.

---

## 5. Architecture & Decisions (4 Vertical Slices)

> **Note on design calls:** Because the user delegated technical choices ("Go with the best choice that you come up with"), concrete format, scoring, and CLI design calls below are marked **[Design Call]** so they can be verified or overridden during spec review.

### Slice 1 — Security & Supply-Chain Firewall (`audit`, `import`, `pack`)

#### 1.1 Static Security Auditor (`crates/perac-core/src/audit.rs`)
- **Scope:** Scans a workspace (`audit::scan_workspace(ws)`) or an arbitrary staged directory/file (`audit::scan_path(path)`), inspecting all markdown assets (`skills/`, `agents/`), plugin manifests (`plugins/*/plugin.json`), MCP manifests (`mcp/*/*.json`, `mcp/*/mcp.json`), and bundled scripts (`*.sh`, `*.ps1`, `*.py`, `*.js`, `*.ts`) within bounded file-size/depth limits (`MAX_SCAN_BYTES = 1 MiB`, `MAX_SCAN_DEPTH = 32`, rejecting symlink escapes).
- **Rule Families [Design Call]:**
  1. `SEC-INJ-*` (**Prompt Injection & Instruction Override**): Detects directive-hijack phrases (`ignore previous/all instructions`, `disregard system prompt`, `you are now`, `override developer rules`, hidden HTML comments `<!-- ... -->` containing override/exfil directives). Severity: `Critical` or `High`.
  2. `SEC-UNI-*` (**Hidden / Deceptive Unicode**): Detects zero-width characters (`U+200B..U+200F`, `U+FEFF` mid-file), bidirectional override/isolate controls (`U+202A..U+202E`, `U+2066..U+2069`), and Unicode Tags block (`U+E0000..U+E007F`). Severity: `Critical`.
  3. `SEC-CMD-*` (**Destructive Shell & Data Exfiltration**): Detects piped remote execution (`curl|wget ... | sh|bash|zsh`, PowerShell `iwr|Invoke-WebRequest ... | iex`, `base64 -d | sh`), catastrophic deletes (`rm -rf /`, `rm -rf ~`), and secret-path harvesting (`~/.ssh`, `~/.aws`, `~/.gnupg`, `.env` combined with `curl`/`nc`/`wget`/HTTP exfil). Severity: `Critical` or `High`.
  4. `SEC-MCP-*` (**MCP Supply-Chain & Execution Risk**): Flags unpinned dynamic package runners (`npx -y <pkg>` without `@x.y.z` version pin, `uvx <pkg>` unpinned), inline shell wrappers (`sh -c`, `bash -c`, `cmd /c`, `powershell -Command`), root/home wildcard paths, and plaintext credential literals inside `env` blocks. Severity: `High` or `Medium`.
  5. `SEC-PERM-*` (**Excessive Privilege Hints**): Flags agents requesting unrestricted tool wildcards (`tools: *` or `all`) combined with write/shell directives or missing description boundaries. Severity: `Low` or `Medium`.
- **False-positive discipline [Design Call]:** Security-documentation skills (like `security-audit`) may mention patterns in prose or illustrative examples. Rules distinguish actionable directive payloads vs. quoted/negated documentation examples where practical, and support explicit per-asset waiver comments or frontmatter `audit-allow: [SEC-CMD-001]` (which is surfaced transparently in the audit report as `waived` rather than silently hidden).
- **Trust Score [Design Call]:** Starts at `100`; deducts `Critical: -35`, `High: -15`, `Medium: -6`, `Low: -2` (clamped to `0..=100`), mapped to grades `A (90–100)`, `B (80–89)`, `C (70–79)`, `D (60–69)`, `F (<60)`.
- **Health Score integration [Design Call]:**
  - Add `trust_score: u8` and `audit_findings: usize` to `GuideReport`.
  - Expand `GuideReport.pillars` from 5 to **6 pillars summing to 100**, preserving `Utilization` so `perac guide --usage` and Slice 3 telemetry continue feeding the Health Score:
    - `Hygiene`: **20**
    - `Wiring`: **20**
    - `Budget & Routing`: **20**
    - `Security`: **15** (new — proportional to `audit::scan_workspace(ws).trust_score`)
    - `Eval Proof`: **15**
    - `Utilization`: **10** (preserved; scored from transcripts + unified telemetry when `--usage` is enabled, baseline full credit when `--usage` is off)
  - Add `GuidedActionKind::FixSecurity` for Critical/High audit findings. Existing tests checking pillar totals (`sum(max_score) == 100`) and pillar names will be updated cleanly alongside the new `Security` pillar.

#### 1.1b First-Class `mcp/<name>/mcp.json` Support [Design Call]
- Extend `Catalog::exists` and `checks::check_mcp` to recognize `mcp/<name>/mcp.json` alongside `package.json` and `Cargo.toml`.
- Canonical schema for `mcp/<name>/mcp.json`:
  ```json
  { "command": "uvx", "args": ["mcp-server-sqlite@0.6.2", "--db-path", "./app.db"], "env": {} }
  ```
- During `perac import`, single-entry `{ "mcpServers": { "<name>": { ... } } }` manifests are automatically normalized into canonical `mcp/<name>/mcp.json`.
- Wire active/profile/plugin `mcp/<name>/mcp.json` entries into `sync::plan_and_apply` so imported MCP servers register across all 8 harnesses alongside the built-in `perac` MCP server.

#### 1.2 Quarantined Import & Portable Packs (`crates/perac-core/src/import.rs`, `crates/perac-core/src/pack.rs`)
- **Supported sources for `perac import <source>`:**
  - Local directory (single skill, agent file, plugin dir, or MCP dir)
  - Local `.perac-pack.json` bundle file
  - Remote Git URL (`https://...`, `git@...`, `file://...`) or shorthand `github:<owner>/<repo>` (expanded to `https://github.com/<owner>/<repo>.git`) with optional `--subpath <rel>` and `--ref <branch|tag|sha>`.
- **Quarantine pipeline:**
  1. Stages source into a temp quarantine directory (cleaned automatically via RAII drop guard). For Git sources, spawns `git clone --depth 1 --single-branch` with `GIT_TERMINAL_PROMPT=0` and `--` before URLs; validates no leading `-` on URLs/refs/subpaths.
  2. Auto-detects asset(s) (`SKILL.md`, `plugin.json`, agent `.md`, `mcp.json`, or multi-asset workspace/pack).
  3. Runs `audit::scan_path` on staged content.
  4. Simulates `budget::collisions` against active workspace assets (showing any new Jaccard `>= 0.5` overlaps and standing token delta).
  5. Simulates lexical `route` delta against workspace `evals/routes/` (if present).
  6. **Compatibility normalization [Design Call]:** External skills/agents are staged as `Status::Trial` in `INDEX.md`, with safe normalizations previewed in dry-run output:
     - Slugifies invalid asset names to kebab-case (`--name` overrides).
     - If `description` does not start with `"Use when"`, prefixes `"Use when "` (or derives a concise `Use when ...` line from the first prose sentence) and displays the exact normalized frontmatter diff in the dry-run preview.
     - Injects `evals: none` in frontmatter if no bundled eval task is present so `perac check` passes cleanly immediately after `--apply`.
  7. **Dry-run by default (`--apply` required):** Displays full preview (`ImportReport`). When `--apply` is passed, **blocks installation if any `Critical` security finding exists** unless `--allow-risky` is explicitly set. Copies files safely (symlink-escape/cycle checked), updates `INDEX.md`, and rolls back cleanly on any error.
- **Portable Pack Lockfile (`perac pack`):**
  - Schema `version = 1` JSON file (`.perac-pack.json`): `{ version, name, created_at, description, trust_score, assets: [{ asset_type, name, path, sha256, files: [{ rel_path, sha256, content_utf8 }] }], profiles, plugins }`.
  - Strictly portable: relative forward-slash paths only, rejects any secret/machine-path findings on `export` unless overridden, verifies SHA-256 integrity of every embedded file on `inspect` and `install`.
  - Commands: `perac pack export [--profile <name> | --plugin <name>] --out <file>`, `perac pack inspect <file>`, `perac pack install <file> [--apply] [--allow-risky]`.

#### 1.3 CLI, MCP & Desktop Surface (Slice 1)
- CLI: `perac audit`, `perac import`, `perac pack`.
- MCP: Add 8th read-only tool `audit_workspace` returning `AuditReport`.
- Desktop: Trust Score pill & Security pillar in Overview; Security Audit drawer/table + Quarantined Import modal in Catalogue (replace basic local-only import with audited quarantine preview before confirm).

---

### Slice 2 — 8-Harness Matrix, Project Overlays (`perac.toml`) & Zero-Bloat Lazy Mode

#### 2.1 Expanded Harness Matrix (`crates/perac-core/src/harness.rs`)
Expand `HarnessKind` from 4 to **8 first-class harnesses** (`HARNESS_NAMES = &["claude", "codex", "cursor", "gemini", "opencode", "windsurf", "cline", "copilot"]`):

| Harness | Global Default Root | Project-Local Root | Skills Target | Agents Target | MCP Config Path & Key |
|---|---|---|---|---|---|
| `claude` | `~/.claude` | `.claude` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `~/.claude.json` / `.mcp.json` (`mcpServers`) |
| `codex` | `~/.codex` | `.codex` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `config.toml` (`[mcp_servers.<name>]`) |
| `cursor` | `~/.cursor` | `.cursor` | `rules/<name>.mdc` (generated/hashed) | `rules/agent-<name>.mdc` (generated/hashed) | `mcp.json` (`mcpServers`) |
| `gemini` | `~/.gemini` | `.gemini` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `settings.json` (`mcpServers`) |
| `opencode` | `~/.config/opencode` | `.opencode` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `opencode.json` (`mcp` with `{ type: "local", command: [...] }`) |
| `windsurf` | `~/.codeium/windsurf` | `.windsurf` | `rules/<name>.md` (generated/hashed) | `rules/agent-<name>.md` (generated/hashed) | `mcp_config.json` (`mcpServers`) |
| `cline` | `~/.cline` | `.clinerules` | `rules/<name>.md` (generated/hashed) | `rules/agent-<name>.md` (generated/hashed) | `cline_mcp_settings.json` (`mcpServers`) |
| `copilot` | `~/.copilot` | `.github` | `instructions/<name>.instructions.md` (generated/hashed) | `agents/<name>.agent.md` (generated/hashed) | `mcp-config.json` (`servers`) |

- **Doctor, Sync & Scope ergonomics for 8 harnesses [Design Call]:**
  - Add `HarnessScope::Global | HarnessScope::Project` and `HarnessAdapter::mcp_config_path_for_scope(&self, base: &Path, scope: HarnessScope) -> PathBuf` (with existing `mcp_config_path(&self, base)` delegating to `HarnessScope::Global` so all existing callers and tests stay intact). In `Project` scope, Claude resolves MCP to `<project_root>/.mcp.json`, OpenCode to `<project_root>/opencode.json`, Copilot to `<project_root>/.github/mcp-config.json`, etc.
  - `doctor::audit` reports all 8 harnesses with `present: bool`; uninstalled harnesses (`present == false`) do **not** penalize the Health Score (scoring denominator remains detected/configured harnesses, matching v3 behavior).
  - `perac sync` without `--target` syncs **detected harnesses** (where root exists) — or the 4 original core harnesses if none exist yet — while explicit `--target <name>` or `--target all` targets any subset of the 8. This prevents creating unsolicited dotfile directories for uninstalled tools.

#### 2.2 Project-Scoped Overlays (`crates/perac-core/src/project.rs`)
- **Manifest (`perac.toml` in a project repo root) [Design Call]:**
  ```toml
  version = 1
  # Optional override; defaults to PERAC_WORKSPACE or ~/.perac
  # workspace = "../my-perac"
  profile = "build"
  plugins = ["quality-guard"]
  harnesses = ["claude", "cursor"]
  sync_mode = "full" # or "lazy"
  budget_max = 800
  guardrails = "policies/guardrails.toml"
  ```
- **Stack detection (`project::detect_stack(dir)`):** Deterministically detects project languages/frameworks from repo marker files (`Cargo.toml` -> Rust, `package.json`/`tsconfig.json` -> TypeScript/Node, `pyproject.toml`/`requirements.txt` -> Python, `go.mod` -> Go, `Dockerfile`/`compose.yml` -> Docker, `.github/workflows` -> GitHub Actions) and recommends matching workspace profiles, plugins, and skills.
- **Project sync (`project::sync(ws, project_dir, apply, force)`):** Resolves the union of `profile` + `plugins` from the global PerAc workspace and materializes them into **project-local harness roots** (table above) using `HarnessScope::Project`.
  - **Portable copy by default [Design Call]:** `project::sync` writes self-contained copied/rendered files (with hash tracking and `.bak-*` backups on conflict) rather than symlinks back to `~/.perac`, so project configs remain git-committable and never break on other machines or Windows without Developer Mode.
  - **`budget_max` semantics [Design Call]:** When `sync_mode = "lazy"`, `budget_max` gates the carried standing footprint (`perac-router` + directly synced agents), while reporting both `full_tokens` and `carried_tokens`. Dry-run by default (`--apply` to write).
- **CLI:** `perac project detect [--dir <path>]`, `perac project init [--dir <path>] [--profile <p>] [--mode full|lazy] [--apply]`, `perac project sync [--dir <path>] [--apply] [--force]`.

#### 2.3 Zero-Bloat Lazy Sync Mode (`SyncMode::Full | SyncMode::Lazy`)
- Added `pub mode: SyncMode` (`#[serde(default)]`, defaulting to `SyncMode::Full`) to `SyncOptions`.
- When `mode == SyncMode::Lazy`:
  - Generates a compact, deterministic **`perac-router`** meta-skill (~60 tokens, written under `<workspace>/.perac-generated/perac-router/SKILL.md` with frontmatter `name: perac-router` and `description: Use when starting any non-trivial task to fetch the best matching specialized skill or workflow on demand via the PerAc MCP resolve_skill tool.`).
  - Syncs **only** `perac-router` for skills (removing stale direct skill links when `--force` is passed) + ensures `perac mcp` is registered.
  - **`agents/*.md` remain directly synced [Design Call]:** Harnesses register subagents by filename under `agents/` and typically carry only 2–5 agents, so Lazy Mode replaces N individual skills with `perac-router` while keeping `agents/*.md` wired directly (`resolve_skill` can still inspect and return agent bodies on demand).
  - **Stateless `doctor` / `guide` / `watcher` detection [Design Call]:** When switching back to `--mode full --apply`, `sync` cleans up `perac-router`. In `doctor::audit`, if a harness has a valid `perac-router` link/file pointing to `<workspace>/.perac-generated/perac-router`, `doctor` classifies that harness as `sync_mode: SyncMode::Lazy`, audits `perac-router` + directly synced `agents` + `perac mcp`, and does **not** flag individual skills as `missing` or `perac-router` as `orphan`/`foreign`.
  - Adds 9th read-only MCP tool **`resolve_skill`** (`{ query, limit?, include_body? }`) to `perac mcp`, which runs PerAc's ranking engine and returns the matched skill/agent's full body + recommended workflow steps on demand.
  - `budget::measure` also computes `lazy_mode_tokens` (~60 tokens + active agents) so the CLI and Desktop UI show exact standing-token savings (e.g., `577 -> ~60 tokens (-90%)`).

---

### Slice 3 — Live Runtime Guardrail Hooks (`hooks`) & Health/Routing Trend History (`history`)

#### 3.1 Guardrail Policy Engine & Harness Hooks (`crates/perac-core/src/hooks.rs`)
- **Declarative Policy File (`<workspace>/policies/guardrails.toml`) [Design Call]:**
  ```toml
  version = 1

  [[rules]]
  id = "block-root-rm"
  tools = ["Bash", "shell", "run_command"]
  pattern = "(?i)\\brm\\s+-[a-z]*r[a-z]*f[a-z]*\\s+(/|~|\\$HOME)(\\s|$)"
  action = "block"
  reason = "Refusing destructive recursive delete against root or home directory."

  [[rules]]
  id = "block-force-push-main"
  tools = ["Bash", "shell", "run_command"]
  pattern = "(?i)\\bgit\\s+push\\b.*(--force|-f\\b).*\\b(main|master)\\b"
  action = "block"
  reason = "Refusing force-push to main/master."

  [[rules]]
  id = "block-secret-exfil"
  tools = ["Bash", "shell", "run_command"]
  pattern = "(?i)(curl|wget|nc|Invoke-WebRequest).*(\\.ssh/id_|\\.aws/credentials|\\.env\\b)"
  action = "block"
  reason = "Refusing command that may exfiltrate local secrets over the network."
  ```
- **Rule Evaluation, Precedence & Project Merge [Design Call]:**
  - Within a policy file, rules evaluate **first-match-wins** in declaration order so narrow `action = "allow"` exceptions can precede broader `action = "block"` rules.
  - `pattern` matches against **extracted target fields** of `tool_input` (`command`, `cmd`, `CommandLine`, `script`, `path`, `file_path`, `url`, or custom `fields = [...]` on a rule), falling back to serialized `tool_input` only if none of those keys exist — avoiding false-positive blocks on file content edits or docs.
  - **Runtime project discovery:** `perac hook` walks upward from payload `cwd` (or process `cwd`) to find `perac.toml`. If a project policy is configured, global `<workspace>/policies/guardrails.toml` `block` rules evaluate **first** (a repo policy cannot weaken global security blocks), followed by additive project rules.
- **Fast Hook Execution (`perac hook <pre-tool|prompt-submit|post-tool> [--format auto|claude|gemini|generic]`):**
  - Reads JSON payload from `stdin` (tolerant parser supporting Claude Code hook schema `{ tool_name, tool_input, prompt, cwd, session_id }`, Gemini CLI hook schema, and generic `{ tool, input, prompt, harness }`).
  - **`pre-tool`:** Evaluates guardrails in `<35ms`. On `block`, writes human-readable `[PerAc guardrail:<rule_id>] <reason>` to `stderr`, emits structured JSON (`{ "decision": "block", "rule_id": ..., "reason": ..., "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": ... } }`) to `stdout`, records a telemetry event, and exits with code **`2`** (standard blocking exit code in Claude Code; `--format gemini` uses `{ "decision": "deny", "reason": ... }` + stderr + exit `2`). On `warn` or `allow`, emits JSON to `stdout` and exits `0`.
  - **`prompt-submit`:** Runs `guide::recommend_for_task` (lexical only, `<35ms`) against `prompt`. If top recommendation confidence `>= 0.35`, emits `{ "additionalContext": "...", "hookSpecificOutput": { "hookEventName": "UserPromptSubmit", "additionalContext": "..." } }` (exit `0`); otherwise emits `{}` (exit `0`).
  - **`post-tool`:** Appends a single JSONL line to `<workspace>/.perac-telemetry/events.jsonl` (`{ ts, harness, event, tool, asset, decision, rule_id }`) and exits `0`.
- **Hook Management (`perac hooks status`, `perac hooks install [--target claude|gemini] [--apply]`):**
  - First-class hook registration for **Claude Code** (`~/.claude/settings.json` `hooks` object, passing `--format claude`) and **Gemini CLI** (`~/.gemini/settings.json` `hooks` object, passing `--format gemini`), preserving existing user hooks, creating `.bak-*` backups, and dry-run by default.
  - Harnesses without standardized JSON hook registries report `unsupported` transparently with setup notes.
- **Unified Telemetry in `usage::scan` [Design Call]:**
  - `usage::scan` merges `<workspace>/.perac-telemetry/events.jsonl` alongside Claude/Codex transcripts with two safety invariants:
    1. **No double-counting:** When native transcripts were scanned for `claude` or `codex`, telemetry asset-usage rows for that same harness are skipped/deduplicated so hooked sessions never inflate usage 2×.
    2. **Preserve `prune --apply` guard:** `events.jsonl` increments `scan.files` for a requested `--source` **only** when it contains at least one asset-invocation event matching that source (`pre-tool` guardrail blocks are tracked separately as `guardrail_events` and never satisfy `prune`'s `scannedFiles > 0` guard).

#### 3.2 Workspace Health & Routing Trend History (`crates/perac-core/src/history.rs`)
- Append-only `<workspace>/.perac-history/snapshots.jsonl` storing complete, consistent `HistorySnapshot` records:
  `{ ts, health_score, grade, trust_score, routing_accuracy, active_assets, total_tokens, collisions, blocked_guardrails }`.
- Smart deduplication: only appends a new snapshot when at least one metric changed or `>= 6 hours` elapsed since the last snapshot (capped cleanly when reading last `N` points, e.g., `limit = 60`).
- **Strict read-only purity [Design Call]:** Read-only CLI commands (`check`, `audit`, `route`, `guide`) and all `perac mcp` tools **never** write to `.perac-history/` by default. Snapshots are recorded explicitly via `perac history record` (or `perac guide --record`) and automatically by the Desktop cockpit on overview refresh (skipping read-only/bundled paths). `crates/perac-core/build.rs` excludes `.perac-*` directories when embedding `templates/starter/`.
- Exposed via `perac history [--limit 30] [--json]`, `perac history record [--json]`, and Desktop IPC (`list_history`, `list_telemetry_events`) with crisp inline SVG sparklines in Overview and a live Guardrail & Telemetry feed in Usage & Pruning.

---

### Slice 4 — Market-Ready Distribution, Shareable Reports & Polish

#### 4.1 Shareable Workspace Report & Health Badge (`crates/perac-core/src/report.rs`)
- `perac report [--format md|svg|json] [--out <path>]`:
  - **`svg`**: Generates a clean, self-contained flat-style shield badge (`PerAc | A 94/100 · Trust 100`) safe to embed in any GitHub README.
  - **`md`**: Generates a crisp shareable Markdown report summarizing Health Score (6 pillars), Trust Score, 8-harness matrix, standing vs. lazy token budget, active plugins, and routing accuracy — strictly scrubbed of absolute/machine paths.
  - **`json`**: Machine-readable snapshot for CI dashboards.

#### 4.2 Cross-Platform Release Pipeline & Installers
- `.github/workflows/release.yml`: Triggered on `v*` tags (and manual `workflow_dispatch`):
  - Builds release `perac` CLI archives for Linux (`x86_64-unknown-linux-gnu`), macOS (`aarch64-apple-darwin`, `x86_64-apple-darwin`), and Windows (`x86_64-pc-windows-msvc`), plus `checksums.txt` (SHA-256).
  - Builds Tauri v2 desktop installers (`.AppImage`/`.deb`, `.dmg`, `.msi`/`.exe`) via `tauri-apps/tauri-action` and attaches all artifacts to the GitHub Release.
- `scripts/install.sh` (POSIX sh for macOS/Linux) and `scripts/install.ps1` (PowerShell for Windows): Zero-dependency installers that detect OS/arch, download the matching release archive + `checksums.txt`, verify SHA-256, and install `perac` into `~/.local/bin` or `%LOCALAPPDATA%\PerAc\bin`.
- **Desktop First-Run Polish & Docs:**
  - Enhance Desktop onboarding card with a 3-step guided setup (`Choose/Create Starter Workspace` -> `Run Security Audit & Health Check` -> `Sync Harnesses or Enable Lazy Mode`).
  - Update `templates/starter/` with `policies/guardrails.toml` and `.gitignore` entries for `.perac-telemetry/` and `.perac-history/`.
  - Update `README.md` and `docs/vision.md` to document v4 completely (8 harnesses, security firewall, lazy mode, project overlays, live guardrails, install one-liners).

---

## 6. Verification Strategy

Every vertical slice must pass before moving to the next:
1. **Rust core unit & integration tests:** New test files (`tests/audit_import_pack.rs`, `tests/project_harnesses_lazy.rs`, `tests/hooks_history_report.rs`) running 100% offline with temp workspaces, local bare git repos, and mock harness roots.
2. **CLI integration tests:** End-to-end tests in `crates/perac-cli/tests/cli.rs` covering all new subcommands, exit codes (`0`/`1`/`2`), dry-run guarantees, and `--json` stdout purity.
3. **Desktop Rust IPC + Frontend Vitest tests:** Command tests in `apps/perac-desktop/src-tauri/` + UI tests in `apps/perac-desktop/src/`.
4. **Workspace quality gates (required after every slice):**
   - `pnpm --dir apps/perac-desktop test`
   - `pnpm --dir apps/perac-desktop build`
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - Starter workspace gates: `perac --workspace templates/starter check`, `audit --min-score 90`, `route --min 0.85`, `eval check`, `budget --profile build --max 800`.

---

## 7. Left to the Builder

- Exact regex patterns and deduplication heuristics inside `audit.rs` and `hooks.rs` (must be `LazyLock<Regex>` and zero-false-positive on `templates/starter/`).
- Exact SVG layout coordinates/colors for the badge (`report.rs`) and Desktop Overview sparklines (matching existing dark-slate/emerald/amber/rose design tokens in `apps/perac-desktop/src/styles.css`).
- Exact file/module decomposition inside `apps/perac-desktop/src/` (keeping secondary views & new modals lazy-loaded via `React.lazy` so initial JS bundle stays lean).
- Exact CLI subcommand aliases and human-readable table formatting (preserving existing `perac-cli` style).
