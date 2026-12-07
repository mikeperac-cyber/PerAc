# PerAc

Local-first, security-hardened, self-guiding, and self-evolving control plane and harness manager for personal agent tooling — a single Rust core (`perac-core`) powering the `perac` CLI, an embedded read-only stdio MCP server (`perac mcp`), runtime guardrail hooks (`perac hook`), and a Tauri v2 desktop cockpit to **audit, quarantine-import, link, budget, guide, evolve, bundle, route, eval, guard, and observe** skills, sub-agents, MCP servers, plugins, and profiles across **8 harnesses**: **Claude, Codex, Cursor, Gemini, OpenCode, Windsurf, Cline, and GitHub Copilot**.

Zero Node.js or Bun runtime dependency.

## Install

### Quick install (prebuilt release binaries, SHA-256 verified)

**macOS / Linux (`~/.local/bin/perac`):**

```sh
curl -fsSL https://raw.githubusercontent.com/mikeperac-cyber/PerAc/main/scripts/install.sh | sh
```

**Windows PowerShell (`%LOCALAPPDATA%\PerAc\bin\perac.exe`):**

```powershell
irm https://raw.githubusercontent.com/mikeperac-cyber/PerAc/main/scripts/install.ps1 | iex
```

Both installers support `PERAC_VERSION` (defaults to `latest`), `PERAC_REPO` (defaults to `mikeperac-cyber/PerAc`), and `PERAC_INSTALL_DIR`.

### Build from source

Requires Rust 2024 (`rustc >= 1.85`):

```bash
cargo build --release -p perac-cli
cargo install --path crates/perac-cli
```

## Repository layout

| Path | What lives there |
| --- | --- |
| `Cargo.toml`, `Cargo.lock` | Rust workspace manifest and pinned dependency lockfile (`edition = "2024"`) |
| `crates/perac-core/` | Pure domain library (single source of truth for workspace parsing, checks, static security firewall, quarantined imports, `.perac-pack.json` packs, budgeting, 8-harness sync/doctor, `--mode lazy`, `perac.toml` project overlays, runtime guardrails & hooks, trend history, reports, transcript usage/pruning, Ollama & OpenAI-compatible routing/evals, 6-pillar health guide, self-evolution, stdio MCP, and starter materialization) |
| `crates/perac-cli/` | `perac` CLI binary (21 subcommands, clap parsing, exit codes, human/JSON formatting) |
| `apps/perac-desktop/` | Tauri v2 desktop cockpit (`src-tauri/` Rust backend calling `perac-core` + `src/` React/TypeScript/Vite UI) |
| `scripts/` | Zero-dependency SHA-256-verified release installers (`install.sh`, `install.ps1`) |
| `templates/starter/` | Embedded optional starter workspace (19 skills + `_template`, 3 agents + `_template`, 4 plugin bundles, 5 profiles, `policies/guardrails.toml`, routing cases, and 7 eval tasks) |
| `docs/vision.md` | Product vision and architecture specification |

## Quick start

Every command targets `--workspace <path>` (falling back to `PERAC_WORKSPACE`, then `~/.perac`) and supports `--json` for machine-readable `stdout`. Mutating commands (`init` hooks/links, `sync`, `doctor --fix`, `prune`, `import`, `pack install`, `project init/sync`, `hooks install`, `evolve apply/rollback`) are **dry-run by default** unless `--apply` is passed.

```bash
# 1. Bootstrap a workspace from the embedded starter template (dry-run sync/hook)
perac init --starter
perac init --starter --apply   # also configure git pre-commit hook, link harnesses, and register `perac mcp`

# 2. Validate workspace rules & run the zero-LLM static security firewall (Trust Score 0–100)
perac check
perac audit
perac audit --min-score 90 --fail-on high

# 3. Measure standing context token cost (Full vs Lazy mode) and description overlaps
perac budget
perac budget --profile build --max 800 --threshold 0.5 --json

# 4. Sync and audit 8 harnesses (Full mode or Zero-Bloat Lazy mode) or a single plugin bundle
perac sync --target claude --apply
perac sync --mode lazy --apply              # replaces N skills with ~41-token `perac-router` + MCP `resolve_skill`
perac sync --target cursor,windsurf,cline,copilot --profile build --apply --force
perac sync --plugin quality-guard --apply
perac doctor --fix --apply

# 5. Quarantine-audit external skills/packs/Git repos and export portable SHA-256 packs
perac import github:owner/repo --subpath skills/my-skill
perac import github:owner/repo --subpath skills/my-skill --apply
perac pack export --profile build --out build.perac-pack.json
perac pack inspect build.perac-pack.json
perac pack install build.perac-pack.json --apply

# 6. Project-local stack detection & `perac.toml` portable overlay sync
perac project detect --dir .
perac project init --dir . --mode lazy --apply
perac project sync --dir . --apply

# 7. Runtime guardrail hooks & live telemetry (Claude Code & Gemini CLI)
perac hooks status
perac hooks install --target claude,gemini --apply
echo '{"tool_name":"Bash","tool_input":{"command":"rm -rf /"}}' | perac hook pre-tool --format claude

# 8. Validate and run prompt routing (offline lexical or via Ollama / OpenAI-compatible API)
perac route --check
perac route --min 0.85
perac route --model qwen2.5:7b --provider ollama --ollama-url http://127.0.0.1:11434
perac route --model local-qwen --provider openai-compat --api-url http://127.0.0.1:1234/v1

# 9. List, validate, run, and override eval tasks
perac eval list
perac eval check
perac eval run code-review-guard --model llama3.2:latest --judge qwen2.5:14b
perac eval override evals/results/code-review-guard-2026-12-07.md --verdict narrow --note "tighten scope"

# 10. Observe transcript + telemetry usage, prune stale assets, and track history trends
perac usage --days 30 --source all
perac usage --unused --stale 90d --strict
perac prune --stale 90d --apply
perac history --limit 30
perac history record

# 11. Diagnose 6-pillar health score, advise tasks, evolve assets, scaffold, and export reports
perac guide
perac guide --task "audit auth security and add regression tests"
perac evolve propose
perac evolve apply --apply
perac evolve mine --days 90 --min-count 3
perac evolve history
perac evolve rollback <record-id> --apply
perac new skill api-contract-guard --description "Use when checking HTTP API contracts before release." --with-eval
perac report --format svg --out perac-badge.svg
perac report --format md --out WORKSPACE-REPORT.md

# 12. Serve the embedded read-only stdio MCP server (9 tools)
perac mcp
```

## Embedded MCP tools (`perac mcp`)

`perac mcp` speaks newline-delimited JSON-RPC 2.0 over stdin/stdout (protocol `2025-06-18`) and exposes 9 read-only tools:

- `find_asset` — rank active skills, agents, MCP servers, and plugins against a query
- `read_asset` — read a workspace asset with strict path confinement inside the workspace root
- `asset_budget` — measure carried context token cost and overlap collisions
- `asset_changelog` — list recent git commits touching the workspace or an asset
- `check_workspace` — run workspace validation rules and return structured findings
- `audit_workspace` — run the static zero-LLM security auditor and return Trust Score, grade, and findings
- `guide_workspace` — compute the 0–100 6-pillar Workspace Health Score (`Hygiene`, `Wiring`, `Budget & Routing`, `Security`, `Eval Proof`, `Utilization`) and prioritized next actions
- `recommend_workflow` — recommend ranked assets, plugin bundles, ambiguity warnings, and a multi-phase workflow for a task
- `resolve_skill` — resolve top matching skills/agents for a task query and return full markdown bodies + workflow steps on demand (used by `--mode lazy` `perac-router`)

## Desktop app (`apps/perac-desktop/`)

`apps/perac-desktop/` packages a native Tauri v2 desktop cockpit whose Rust backend (`src-tauri/`) calls `perac-core` directly alongside a React + TypeScript + Vite UI (`src/`).

Features:

- **System tray & minimize-to-tray:** quick actions for `Open PerAc`, `Sync All Harnesses`, `Run Doctor`, and `Quit`, plus a live health status tooltip.
- **Background filesystem watcher & notifications:** debounced watching across the active workspace, `.perac-telemetry`, and all 8 harness target directories (`claude`, `codex`, `cursor`, `gemini`, `opencode`, `windsurf`, `cline`, `copilot`), pushing live `perac://health-updated` events and native desktop notifications on drift or check failures.
- **3-step guided onboarding & 5 cockpit views:**
  - **Overview:** 6-pillar Workspace Health Score ring, Trust Score badge (`0–100`, `A–F`), SVG trend sparklines for Health Score & Trust Score from `.perac-history/snapshots.jsonl`, Full/Lazy Mode sync toggle with live token-savings indicator (`total_tokens -> lazy_tokens`), 8-harness matrix (detected harnesses highlighted + uninstalled harnesses shown subtly), and 1-click **Export Badge / Report** (SVG shield badge, Markdown summary, or JSON).
  - **Guidance & Evolution:** Smart Task Advisor, Self-Evolution Studio (offline or Ollama/OpenAI-compatible proposals, diff previews, dry-run/apply), Evolution History with 1-click rollback, and Transcript Prompt Gap Miner with 1-click skill scaffolding.
  - **Catalogue:** collapsible **Security Audit** panel (Trust Score, files scanned, waived count, severity-ranked findings), **Quarantined Import** modal (local dir, `.perac-pack.json`, Git URL / `github:owner/repo` with pre-install audit, normalization notes, collision & route impact preview, and `--allow-risky` critical block guard), Plugin Bundles with per-bundle sync, `+ New Asset` scaffolding with live standing token & overlap preview, status/profile management, and external editor launch.
  - **Routing & Evals:** lexical or LLM-assisted (Ollama or OpenAI-compatible) prompt routing, confusion-pair jump to Evolution Lab, eval runs, and manual verdict overrides.
  - **Usage & Pruning:** transcript + telemetry usage scan (including `guardrail_events` metric pill), **Runtime Guardrails & Hooks** installer & status inspector (dry-run/apply for Claude Code and Gemini CLI, transparent unsupported status for others), **Live Guardrail & Telemetry Activity Feed**, and Pruning Scorecard.
  - **Command Palette & Settings:** `Ctrl+K` / `Cmd+K` switcher across views, assets, plugins, and v4 quick actions (`Security Audit`, `Quarantined Import`, `Export Health Report`, `Install Guardrail Hooks`, `Sync All Harnesses`, `Repair Harnesses`), plus Settings modal.

Frontend development, testing, and building (requires Node.js and `pnpm`; Linux builds also require Tauri v2 system libraries `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libssl-dev`, and `patchelf`):

```bash
pnpm --dir apps/perac-desktop install
pnpm --dir apps/perac-desktop dev     # Vite dev server on http://localhost:5173
pnpm --dir apps/perac-desktop test    # Vitest suite
pnpm --dir apps/perac-desktop build   # Typecheck (tsc --noEmit) + Vite production bundle
cargo build -p perac-desktop          # Compile the Tauri Rust shell
```

## Verification

```bash
pnpm --dir apps/perac-desktop test
pnpm --dir apps/perac-desktop build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
