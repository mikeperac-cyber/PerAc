# PerAc

Local-first control plane and harness manager for personal agent tooling — a single Rust core (`perac-core`) powering the `perac` CLI and an embedded read-only stdio MCP server (`perac mcp`) to **link, budget, validate, route, eval, and observe** skills, sub-agents, MCP servers, and profiles across **Claude, Codex, Cursor, and Gemini**.

Zero Node.js or Bun runtime dependency.

## Repository layout

| Path | What lives there |
| --- | --- |
| `Cargo.toml`, `Cargo.lock` | Rust workspace manifest and pinned dependency lockfile (`edition = "2024"`) |
| `crates/perac-core/` | Pure domain library (single source of truth for workspace parsing, checks, budgeting, 4-harness sync/doctor, transcript usage/pruning, Ollama routing/evals, stdio MCP, and starter materialization) |
| `crates/perac-cli/` | `perac` CLI binary (10 subcommands, clap parsing, exit codes, human/JSON formatting) |
| `templates/starter/` | Embedded optional starter workspace (13 software-building skills, `asset-auditor` agent, `build`/`web`/`all` profiles, routing cases, and eval tasks) |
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

# 4. Sync and audit harness targets (claude, codex, cursor, gemini)
perac sync --target claude --apply
perac sync --target cursor --profile build --apply --force
perac doctor --fix --apply

# 5. Validate and run prompt routing (offline lexical or via Ollama)
perac route --check
perac route --min 0.8
perac route --model qwen2.5:7b --ollama-url http://127.0.0.1:11434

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

# 8. Serve the embedded read-only stdio MCP server (5 tools)
perac mcp
```

## Embedded MCP tools (`perac mcp`)

`perac mcp` speaks newline-delimited JSON-RPC 2.0 over stdin/stdout (protocol `2025-06-18`) and exposes 5 read-only tools:

- `find_asset` — rank active skills, agents, MCP servers, and plugins against a query
- `read_asset` — read a workspace asset with strict path confinement inside the workspace root
- `asset_budget` — measure carried context token cost and overlap collisions
- `asset_changelog` — list recent git commits touching the workspace or an asset
- `check_workspace` — run workspace validation rules and return structured findings

## Verification

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
