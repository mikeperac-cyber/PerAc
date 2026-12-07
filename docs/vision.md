# PerAc — Product Vision & Architecture Spec

## 1. One-Sentence Definition

**PerAc** is a local-first **control plane and harness manager** for personal agent tooling — a single Rust core (`perac-core`) powering a CLI (`perac`), an embedded read-only MCP server (`perac mcp`), deterministic runtime guardrail hooks (`perac hook`), and a lightweight Tauri v2 desktop cockpit — to **audit, quarantine-import, link, budget, test, route, evolve, guard, and observe** skills, agents, MCP servers, plugins, and profiles across **Claude, Codex, Cursor, Gemini, OpenCode, Windsurf, Cline, and GitHub Copilot** from one pure git-backed workspace.

## 2. Target User & Product Boundary

- **Who it is for:** Developers managing personal or team agent tooling across repositories and machines, packaged cleanly for standalone cross-platform distribution.
- **Core value:** One fast, zero-Node Rust control plane that keeps AI coding agents fast, safe, and sharp across every repo and harness.
- **Tool vs. data separation:**
  - **PerAc (the tool):** A compiled Rust workspace (`perac-core`, `perac-cli`, `perac-desktop`) with zero Node.js or Bun runtime dependency.
  - **User workspace (the data):** Any pure git-backed directory (default `~/.perac`, overridable via `PERAC_WORKSPACE` or `--workspace <path>`, or chosen in the desktop app) containing `skills/`, `agents/`, `mcp/`, `plugins/`, `profiles/`, `policies/`, `evals/`, and `INDEX.md`.
  - **Project-local overlays (`perac.toml`):** Optional per-repository manifest pointing to a profile, plugin list, target harnesses, `sync_mode` (`full` or `lazy`), `budget_max`, and repo guardrail policy.
  - Skills may be authored directly or safely imported via quarantine (`perac import` / `perac pack`). There is no mandatory pipeline-chain rule.
  - The starter catalog (19 skills + `_template`, 3 agents + `_template`, 4 plugin bundles, 5 profiles, `policies/guardrails.toml`, routing cases, and 7 eval tasks) ships embedded inside `perac-core` from `templates/starter/` and is materialized on demand by `perac init --starter`.

## 3. Global Constraints

- **Runtime dependency floor:** Zero Node.js or Bun runtime required to run `perac` CLI, `perac mcp`, `perac hook`, or `perac-desktop` (Node/pnpm is build-time only for the Tauri frontend bundle).
- **Rust toolchain:** Rust 2024 edition (`rustc >= 1.85`), single Cargo workspace with `perac-core` as the sole owner of domain logic — neither `perac-cli` nor `perac-desktop` duplicates validation, auditing, importing, linking, budgeting, routing, evals, guardrails, history, reporting, or usage scanning.
- **Cross-platform:** Full parity on Windows (junctions/file symlinks/fallback copy tracking, forward-slash normalized workspace paths), macOS, and Linux.
- **Safety & dry-run by default:** Never mutate harness files, workspace assets, `INDEX.md`, or `perac.toml` without `--apply` (dry-run by default for mutating commands) and always preserve timestamped `.bak-*` backups before replacing existing files. Never commit or emit machine-specific absolute paths in `.perac-pack.json`, `.perac-history/`, or `perac report` outputs. Enforce strict `Workspace::confine` path confinement and non-interactive git cloning (`GIT_TERMINAL_PROMPT=0` + `--`).
- **Deterministic core, optional local AI:** Security scanning (`audit`), hook enforcement (`hook`), lexical routing (`route`), stack detection (`project detect`), health scoring (`guide`), and offline evolution (`evolve propose`) are 100% deterministic and offline. Optional LLM-backed routing, eval execution, LLM-as-judge grading, and assisted evolution run against **Ollama** or **OpenAI-compatible** APIs through `LlmProvider`.
- **Control plane, not an editor:** The Tauri desktop app manages diagnostics, security audits, quarantined imports, profiles, statuses (`active` | `trial` | `deprecated`), harness sync/repair, hook installation, pruning, and LLM route/eval/evolution runs; editing `SKILL.md` or agent prose delegates to the user's configured external editor (`$EDITOR` / OS default).

## 4. Workspace Data Contract

A PerAc workspace directory has the following layout:

```text
<workspace>/
├── INDEX.md                     # Flat table: Type | Name | Path | What it's for | Harnesses | Status
├── skills/<name>/SKILL.md       # YAML frontmatter (name, description, optional evals: none, audit-allow) + body
├── agents/<name>.md             # YAML frontmatter (name, description, tools, model, optional evals: none) + body
├── mcp/<name>/                  # Canonical mcp.json (or package.json / Cargo.toml)
├── plugins/<name>/plugin.json   # Versioned bundle referencing skills, agents, and mcp servers
├── profiles/<name>.json         # { description, skills: [...], agents: [...], mcp: [...] }
├── policies/guardrails.toml     # Deterministic runtime pre-tool rules (block / warn / allow)
├── .perac-generated/            # Generated lazy-mode `perac-router/SKILL.md`
├── .perac-history/              # Append-only deduplicated health/trust/route snapshots (`snapshots.jsonl`)
├── .perac-telemetry/            # Runtime hook & post-tool events (`events.jsonl`)
├── .perac-evolution/            # Atomic pre-evolution file snapshots for rollback
└── evals/
    ├── routes/*.md              # `- <prompt> -> skills/<name>` or `agents/<name>`
    ├── tasks/<name>.md          # Frontmatter (asset, repeats) + `## Prompt` + `## Pass criteria`
    └── results/<task>-<date>.md # Recorded judge/human verdicts (baseline vs with-asset)
```

Naming & status rules:
- Asset names match `^[a-z0-9][a-z0-9-]*$`. Entries prefixed with `_` or `.` are skipped as templates/hidden files.
- `description` on every skill and agent is required and must start with `Use when` (case-insensitive) because harnesses and `perac` route on it.
- `Status` is one of `active`, `trial`, or `deprecated`. Deprecated assets are excluded from harness sync and standing context budget totals.
- `Harnesses` lists any subset of `claude`, `codex`, `cursor`, `gemini`, `opencode`, `windsurf`, `cline`, `copilot`, or `—` (all harnesses).

## 5. Architecture Pillars & Consolidated CLI (`perac`)

All commands accept `--workspace <path>` (falling back to `PERAC_WORKSPACE`, then `~/.perac`) and `--json` where structured output applies.

| Command | Pillar | Responsibility |
| --- | --- | --- |
| `perac init` | Bootstrap | Create or connect a workspace (optionally copying `templates/starter/`), configure git pre-commit hook, run initial harness sync, and register `perac mcp`. |
| `perac check` | Validate | Validate frontmatter, `Use when` descriptions, `INDEX.md` parity, harnesses, statuses, profiles, plugins, eval references, secrets, machine paths, `*.local.json`, and `.env` files. |
| `perac audit` | Security | Static zero-LLM firewall scanning for prompt injection (`SEC-INJ-*`), deceptive Unicode (`SEC-UNI-*`), destructive shell/exfiltration (`SEC-CMD-*`), MCP supply-chain risks (`SEC-MCP-*`), and over-broad permissions (`SEC-PERM-*`), emitting a 0–100 Trust Score (`A–F`) and `--min-score` / `--fail-on` CI gates. |
| `perac import` | Security | Quarantine-stage external local dirs, `.perac-pack.json` bundles, or Git URLs (`github:<owner>/<repo>`), normalize compatibility (`trial` status, `Use when` prefix, `evals: none`, canonical `mcp.json`), preview security/collision/routing impact, and block `Critical` findings without `--allow-risky`. |
| `perac pack` | Distribute | `export`, `inspect`, and `install` portable, path-scrubbed, SHA-256-verified `.perac-pack.json` lockfiles. |
| `perac sync` | Link | Wire skills, agents, profiles, plugins, and MCP server configs across all 8 harnesses in `full` mode or zero-bloat `--mode lazy` (`perac-router` + MCP `resolve_skill`). |
| `perac doctor` | Link | Audit link health across all 8 harnesses (`linked`, `missing`, `dangling`, `foreign`, `copy`, `drifted`, `orphan`, `sync_mode`), verify MCP registrations & git hooks, and repair mechanical issues with `--fix --apply`. |
| `perac project` | Overlay | Detect repo stacks (`detect`), initialize `perac.toml` (`init`), and materialize portable project-local harness overlays (`sync`). |
| `perac budget` | Budget | Estimate standing context token cost per active asset and profile (plus `--mode lazy` footprint), detect Jaccard overlaps (`>= 0.5`), and gate on `--max <tokens>`. |
| `perac route` | Route | Evaluate `evals/routes/*.md` via offline lexical scoring or Ollama/OpenAI-compatible LLM routing, reporting accuracy, misses, confusion pairs, and `--min <0..1>` gates. |
| `perac eval` | Test | Validate eval tasks, run baseline vs. with-asset prompts with LLM-as-judge grading, write `evals/results/`, and record human `override` verdicts (`keep` / `narrow` / `remove`). |
| `perac hook` / `hooks` | Guard | Inspect/install runtime hooks for Claude Code & Gemini CLI (`perac hooks status|install`) and execute fast deterministic `<35ms` `pre-tool`, `prompt-submit`, and `post-tool` stdin handlers (`perac hook ...`). |
| `perac usage` / `prune` | Observe | Merge Claude/Codex transcripts with `.perac-telemetry/events.jsonl` (without double-counting or bypassing `prune`'s zero-transcript guard) and recommend `keep` / `narrow` / `deprecate`. |
| `perac guide` | Guide | Compute the 6-pillar **Workspace Health Score (`0–100`)** — `Hygiene (20)`, `Wiring (20)`, `Budget & Routing (20)`, `Security (15)`, `Eval Proof (15)`, `Utilization (10)` — plus Trust Score, prioritized `GuidedActions`, and task workflow recommendations (`--task`). |
| `perac evolve` | Evolve | Propose verified description rewrites, eval tasks, and route cases (`propose`), apply with atomic snapshots (`apply`), roll back (`rollback`), and mine recurring uncovered user prompts from transcripts (`mine`). |
| `perac new` | Scaffold | Scaffold check-clean skills, agents, or plugins (`--with-eval`) and update `INDEX.md`. |
| `perac history` | Trends | View or record deduplicated snapshots of Health Score, Trust Score, routing accuracy, tokens, collisions, and blocked guardrails in `.perac-history/snapshots.jsonl`. |
| `perac report` | Share | Generate path-scrubbed SVG shield badges (`--format svg`), Markdown summaries (`--format md`), or JSON snapshots (`--format json`). |
| `perac mcp` | Agent API | Embedded read-only stdio MCP server (JSON-RPC 2.0, `2025-06-18`) exposing 9 tools: `find_asset`, `read_asset`, `asset_budget`, `asset_changelog`, `check_workspace`, `audit_workspace`, `guide_workspace`, `recommend_workflow`, and `resolve_skill`. |

## 6. First-Class 8-Harness Matrix

Every harness implements one `HarnessAdapter` trait in `perac-core`:

| Harness | Global Default Root | Project-Local Root | Skills Target | Agents Target | MCP Config Path & Key |
| --- | --- | --- | --- | --- | --- |
| `claude` | `~/.claude` | `.claude` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `~/.claude.json` / `.mcp.json` (`mcpServers`) |
| `codex` | `~/.codex` | `.codex` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `config.toml` (`[mcp_servers.<name>]`) |
| `cursor` | `~/.cursor` | `.cursor` | `rules/<name>.mdc` (generated/hashed) | `rules/agent-<name>.mdc` (generated/hashed) | `mcp.json` (`mcpServers`) |
| `gemini` | `~/.gemini` | `.gemini` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `settings.json` (`mcpServers`) |
| `opencode` | `~/.config/opencode` | `.opencode` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `opencode.json` (`mcp` local command array) |
| `windsurf` | `~/.codeium/windsurf` | `.windsurf` | `rules/<name>.md` (generated/hashed) | `rules/agent-<name>.md` (generated/hashed) | `mcp_config.json` (`mcpServers`) |
| `cline` | `~/.cline` | `.clinerules` | `rules/<name>.md` (generated/hashed) | `rules/agent-<name>.md` (generated/hashed) | `cline_mcp_settings.json` (`mcpServers`) |
| `copilot` | `~/.copilot` | `.github` | `instructions/<name>.instructions.md` (generated/hashed) | `agents/<name>.agent.md` (generated/hashed) | `mcp-config.json` (`servers`) |

Notes:
- Uninstalled harnesses (`present == false`) do not penalize the Health Score; `perac sync` without `--target` syncs detected harnesses (or the 4 core harnesses if none exist yet), while `--target <name>` or `--target all` targets any subset of all 8.
- Generated rule/instruction adapters (`cursor`, `windsurf`, `cline`, `copilot`) embed deterministic content hashes so `doctor` detects drift identically to symlinked files and repairs cleanly with backups.

## 7. Tauri v2 Desktop App (`apps/perac-desktop`)

The desktop app links directly against `perac-core` in Rust (no Node sidecar, no duplicated domain logic) and lazy-loads secondary views and modals via `React.lazy` + `Suspense`.

### OS Capabilities
- **System Tray:** Live health icon/status tooltip (OK / Drift / Check Errors) and quick menu (`Open PerAc`, `Sync All Harnesses`, `Run Doctor`, `Quit`).
- **Background Watcher (`notify`):** Debounced filesystem watcher over `<workspace>`, `.perac-telemetry`, and all 8 harness roots; emits `perac://health-updated` to the UI.
- **Native Notifications:** Throttled OS alerts when links drift/break, checks fail, or standing budget exceeds the configured limit.

### Interactive Control-Plane Views (5 Views + Onboarding + Palette)
1. **3-Step Guided Onboarding:** `1. Initialize Starter Workspace` -> `2. Audit & Check Health` -> `3. Sync Harnesses or Enable Lazy Mode`.
2. **Overview:** 6-pillar Health Score ring, Trust Score badge, Health & Trust SVG trend sparklines, Guided Next Best Actions (including `fix-security` jump), 8-harness matrix with Full/Lazy Mode sync toggle and standing token savings (`total_tokens -> lazy_tokens`), 1-click **Export Badge / Report** (SVG/Markdown/JSON), severity-ranked findings, profile budgets, and description collisions.
3. **Guidance & Evolution:** Smart Task Advisor, Self-Evolution Studio (offline + Ollama/OpenAI-compat), Evolution History with atomic rollback, and Prompt Gap Miner with 1-click skill scaffolding.
4. **Catalogue & Security:** Collapsible Security Audit panel (`trust_score`, `files_scanned`, `waived_count`, severity-ranked findings), Quarantined Import modal (local/pack/Git URL/`github:owner/repo`, pre-install audit, normalization notes, collision & route impact preview, `--allow-risky` critical guard), Plugin Bundles with per-bundle sync, `+ New Asset` scaffolding with live budget & overlap preview, status/profile toggles, and external editor launch.
5. **Routing & Evals:** Offline lexical + Ollama/OpenAI-compatible routing, confusion-pair jump to Evolution Lab, eval execution + LLM-as-judge grading, and human verdict overrides.
6. **Usage & Pruning:** Transcript + telemetry scan (`guardrail_events` metric pill), Runtime Guardrails & Hooks status/installer (dry-run & apply for Claude Code and Gemini CLI, transparent unsupported reporting for others), Live Guardrail & Telemetry Activity Feed, and Pruning Scorecard.
7. **Command Palette (`Ctrl+K` / `Cmd+K`) & Settings:** Instant keyboard access across views, assets, plugins, and v4 quick actions (`Security Audit`, `Quarantined Import`, `Export Health Report`, `Install Guardrail Hooks`, `Sync All Harnesses`, `Repair Harnesses`), plus Settings modal.

## 8. Explicit Non-Goals

- Hosted SaaS marketplace, cloud account auth, public user ratings, or remote registry server
- Multi-user live collaboration or CRDT editing
- Built-in markdown/code editor inside the Tauri app
- Mandatory LLM dependency for static security scanning, guardrails, or lexical routing
- Node.js or Bun runtime dependencies in the shipped CLI, MCP server, or desktop app

## 9. Repository Layout & Release Distribution

```text
PerAc/
├── Cargo.toml                  # Rust workspace manifest
├── crates/
│   ├── perac-core/             # Domain library (single source of truth)
│   └── perac-cli/              # `perac` binary (21 subcommands, including `perac mcp`)
├── apps/
│   └── perac-desktop/          # Tauri v2 desktop shell + Vite/TypeScript UI
├── scripts/
│   ├── install.sh              # POSIX installer (macOS/Linux, SHA-256 verified)
│   └── install.ps1             # Windows PowerShell installer (SHA-256 verified)
├── templates/
│   └── starter/                # Optional starter workspace + policies/guardrails.toml
├── docs/
│   ├── vision.md               # This document
│   └── superpowers/            # Subsystem specs & implementation plans
└── .github/workflows/
    ├── ci.yml                  # fmt, clippy, tests, starter gates, desktop build
    └── release.yml             # Cross-platform CLI + checksums + Tauri release installers
```
