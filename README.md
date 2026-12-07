# PerAc

Local-first, self-guiding, and self-evolving control plane and harness manager for personal agent tooling — a single Rust core (`perac-core`) powering the `perac` CLI, an embedded read-only stdio MCP server (`perac mcp`), and a Tauri v2 desktop cockpit to **link, budget, validate, guide, evolve, bundle, route, eval, and observe** skills, sub-agents, MCP servers, plugins, and profiles across **Claude, Codex, Cursor, and Gemini**.

Zero Node.js or Bun runtime dependency.

## Repository layout

| Path | What lives there |
| --- | --- |
| `Cargo.toml`, `Cargo.lock` | Rust workspace manifest and pinned dependency lockfile (`edition = "2024"`) |
| `crates/perac-core/` | Pure domain library (single source of truth for workspace parsing, checks, budgeting, 4-harness sync/doctor, plugin bundles, scaffolding, transcript usage/pruning, Ollama & OpenAI-compatible routing/evals, health guide, self-evolution, stdio MCP, and starter materialization) |
| `crates/perac-cli/` | `perac` CLI binary (13 subcommands, clap parsing, exit codes, human/JSON formatting) |
| `apps/perac-desktop/` | Tauri v2 desktop app (`src-tauri/` Rust backend calling `perac-core` + `src/` React/TypeScript/Vite UI) |
| `templates/starter/` | Embedded optional starter workspace (19 skills + `_template`, 3 agents + `_template`, 4 plugin bundles, 5 profiles, routing cases, and eval tasks) |
| `docs/vision.md` | Product vision and architecture specification |

## Build & install

Requires Rust 2024 (`rustc >= 1.85`):

```bash
cargo build --release -p perac-cli
cargo install --path crates/perac-cli
```

## Quick start

Every command targets `--workspace <path>` (falling back to `PERAC_WORKSPACE`, then `~/.perac`) and supports `--json` for machine-readable `stdout`. Mutating commands (`init` hooks/links, `sync`, `doctor --fix`, `prune`) are **dry-run by default** unless `--apply` is passed.

```bash
# 1. Bootstrap a workspace from the embedded starter template (dry-run sync/hook)
perac init --starter
perac init --starter --apply   # also configure git pre-commit hook, link harnesses, and register `perac mcp`

# 2. Validate workspace rules, INDEX.md parity, eval coverage, secrets, and machine paths
perac check
perac check --quiet
perac check --json

# 3. Measure standing context token cost and description overlaps
perac budget
perac budget --profile build --max 800 --threshold 0.5 --json

# 4. Sync and audit harness targets (claude, codex, cursor, gemini) or a single plugin bundle
perac sync --target claude --apply
perac sync --target cursor --profile build --apply --force
perac sync --plugin quality-guard --apply
perac doctor --fix --apply

# 5. Validate and run prompt routing (offline lexical or via Ollama / OpenAI-compatible API)
perac route --check
perac route --min 0.8
perac route --model qwen2.5:7b --provider ollama --ollama-url http://127.0.0.1:11434
perac route --model local-qwen --provider openai-compat --api-url http://127.0.0.1:1234/v1

# 6. List, validate, run, and override eval tasks
perac eval list
perac eval check
perac eval run code-review-guard --model llama3.2:latest --judge qwen2.5:14b
perac eval override evals/results/code-review-guard-2026-12-07.md --verdict narrow --note "tighten scope"

# 7. Observe transcript usage and prune unused assets
perac usage --days 30 --source all
perac usage --unused --stale 90d --strict
perac prune --stale 90d
perac prune --stale 90d --apply

# 8. Diagnose workspace health, get task workflows, evolve assets, and scaffold new ones
perac guide
perac guide --task "audit auth security and add regression tests"
perac evolve propose
perac evolve apply --apply
perac evolve mine --days 90 --min-count 3
perac evolve history
perac evolve rollback <record-id> --apply
perac new skill api-contract-guard --description "Use when checking HTTP API contracts before release." --with-eval

# 9. Serve the embedded read-only stdio MCP server (7 tools)
perac mcp
```

## Embedded MCP tools (`perac mcp`)

`perac mcp` speaks newline-delimited JSON-RPC 2.0 over stdin/stdout (protocol `2025-06-18`) and exposes 7 read-only tools:

- `find_asset` — rank active skills, agents, MCP servers, and plugins against a query
- `read_asset` — read a workspace asset with strict path confinement inside the workspace root
- `asset_budget` — measure carried context token cost and overlap collisions
- `asset_changelog` — list recent git commits touching the workspace or an asset
- `check_workspace` — run workspace validation rules and return structured findings
- `guide_workspace` — compute the 0–100 5-pillar Workspace Health Score and prioritized next actions
- `recommend_workflow` — recommend ranked assets, plugin bundles, ambiguity warnings, and a multi-phase workflow for a task

## Desktop app (`apps/perac-desktop/`)

`apps/perac-desktop/` packages a native Tauri v2 desktop application whose Rust backend (`src-tauri/`) calls `perac-core` directly alongside a React + TypeScript + Vite UI (`src/`).

Features:

- **System tray & minimize-to-tray:** quick actions for `Open PerAc`, `Sync All Harnesses`, `Run Doctor`, and `Quit`, plus a live health status tooltip.
- **Background filesystem watcher & notifications:** debounced watching across the active workspace and 4 harness target directories (`claude`, `codex`, `cursor`, `gemini`), pushing live `perac://health-updated` events to the UI and sending native desktop notifications on health drift or error transitions.
- **5 workspace views, Command Palette, Settings, & onboarding:**
  - **Overview:** 5-pillar Workspace Health Score cockpit (radial score ring, grade `A`–`F`, and Guided Next Best Actions), workspace check findings, standing context token budget, and 4-harness sync & doctor controls.
  - **Guidance & Evolution:** Smart Task Advisor (ranked assets, ambiguity warnings, plugin hints, and synthesized workflow chains), Self-Evolution Studio (offline or Ollama/OpenAI-compatible proposals, before/after diff previews, dry-run/apply), Evolution History with 1-click snapshot rollback, and Transcript Prompt Gap Miner with 1-click skill scaffolding.
  - **Catalogue:** search/filter skills, agents, MCP servers, plugins, and profiles; inspect and sync Plugin Bundles; scaffold new skills, agents, or plugins via `+ New Asset` with live standing token & overlap collision preview; toggle asset status and profile membership; import skills; and open assets in the default editor.
  - **Routing & Evals:** run lexical or LLM-assisted (Ollama or OpenAI-compatible) prompt routing, jump straight to the Evolution Lab from confusion pairs, execute eval suites, and record manual verdict overrides.
  - **Usage & Pruning:** inspect transcript usage across Claude & Codex JSONL logs (with explicit reporting when Cursor or Gemini logs are unsupported), and dry-run or apply stale-asset pruning.
  - **Command Palette & Settings:** `Ctrl+K` / `Cmd+K` keyboard switcher across views, assets, plugins, and quick actions, plus a Settings modal for workspace path, provider defaults, URLs, budget limit, and stale window.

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
