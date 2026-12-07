# PerAc — Product Vision & Architecture Spec

## 1. One-Sentence Definition

**PerAc** is a local-first **control plane and harness manager** for a solo developer's agent tooling — a single Rust core powering a CLI (`perac`), an embedded read-only MCP server (`perac mcp`), and a lightweight Tauri v2 desktop app — to **link, budget, test, route, and observe any skills, agents, MCP servers, and profiles** across **Claude, Codex, Cursor, and Gemini** from one pure git-backed workspace.

## 2. Target User & Product Boundary

- **Who it is for:** One developer managing personal agent tooling across machines, structured cleanly enough to be open-sourced and installed as a standalone tool.
- **Core value:** The control plane and harness manager — not a hardcoded skill pack.
- **Tool vs. data separation:**
  - **PerAc (the tool):** A compiled Rust workspace (`perac-core`, `perac-cli`, `perac-desktop`) with zero Node.js or Bun runtime dependency.
  - **User workspace (the data):** Any pure git-backed directory (default `~/.perac`, overridable via `PERAC_WORKSPACE` or `--workspace <path>`, or chosen in the desktop app) containing `skills/`, `agents/`, `mcp/`, `profiles/`, `evals/`, and `INDEX.md`.
  - Skills may be authored directly or imported from external sources. There is **no mandatory pipeline-chain rule** (`pipeline: none` waivers are retired).
  - The original 13 software-building skills and `asset-auditor` agent ship in `templates/starter/` as an optional starter workspace scaffolded by `perac init --starter`.

## 3. Global Constraints

- **Runtime dependency floor:** Zero Node.js or Bun runtime required to run `perac` CLI, `perac mcp`, or `perac-desktop` (Node/pnpm is build-time only for the Tauri frontend bundle).
- **Rust toolchain:** Rust 2024 edition (`rustc >= 1.85`), single Cargo workspace with `perac-core` as the sole owner of domain logic — neither `perac-cli` nor `perac-desktop` re-implements validation, linking, budgeting, routing, evals, or usage scanning.
- **Cross-platform:** Must work identically on Windows (junctions/file symlinks/fallback copy tracking, forward-slash normalized workspace paths), macOS, and Linux.
- **Safety:** Never mutate harness files without `--apply` (dry-run by default for destructive/mutating sync/prune/repair operations) or timestamped `.bak-*` backup before replacing existing files; never commit or emit machine-specific absolute paths in portable snapshots/exports; enforce path confinement inside the configured workspace root.
- **Local-first AI execution:** Model-backed routing, eval execution, and LLM-as-judge grading run against **Ollama** (`http://127.0.0.1:11434` by default, configurable via `OLLAMA_HOST` or `--ollama-url`) through an extensible `LlmProvider` trait so cloud APIs or local harness CLIs can plug in later without changing core eval/route code.
- **Control plane, not an editor:** The Tauri desktop app manages profiles, statuses (`active` | `trial` | `deprecated`), harness sync/repair, pruning, and Ollama route/eval runs; editing `SKILL.md` or agent prose delegates to the user's configured external editor (`$EDITOR` / OS default / VS Code / Cursor).

## 4. Workspace Data Contract

A PerAc workspace directory has the following layout:

```text
<workspace>/
├── INDEX.md                 # Flat table: Type | Name | Path | What it's for | Harnesses | Status
├── skills/<name>/SKILL.md   # YAML frontmatter (name, description, optional evals: none) + body
├── agents/<name>.md         # YAML frontmatter (name, description, tools, model, optional evals: none) + body
├── mcp/<name>/              # Optional local MCP server folders (manifest + build/command metadata)
├── profiles/<name>.json     # { description, skills: [...], agents: [...], mcp: [...] }
└── evals/
    ├── routes/*.md          # `- <prompt> -> skills/<name>` or `agents/<name>`
    ├── tasks/<name>.md      # Frontmatter (asset, repeats) + `## Prompt` + `## Pass criteria`
    └── results/<task>-<date>.md  # Recorded judge/human verdicts (baseline vs with-asset)
```

Naming & status rules:
- Asset names match `^[a-z0-9][a-z0-9-]*$`. Entries prefixed with `_` or `.` are skipped as templates/hidden files.
- `description` on every skill and agent is required and must start with `Use when` (case-insensitive) because harnesses route on it.
- `Status` is one of `active`, `trial`, or `deprecated`. Deprecated assets are excluded from harness sync and context budget totals.
- `Harnesses` lists any subset of `claude`, `codex`, `cursor`, `gemini`, or `—` (all harnesses).

## 5. Five Core Pillars & Consolidated CLI (`perac`)

All commands accept `--workspace <path>` (falling back to `PERAC_WORKSPACE`, then `~/.perac`) and `--json` where structured output applies.

| Command | Pillar | Responsibility |
| --- | --- | --- |
| `perac init` | Bootstrap | Point at or create a workspace (optionally copying `templates/starter/`), configure git pre-commit hook, run initial harness sync, and register `perac mcp`. |
| `perac sync` | Link | Wire skills, agents, profiles, and MCP server registrations into `claude`, `codex`, `cursor`, and `gemini` (`--target`, `--profile`, `--apply`, `--force`). Dry-run by default. |
| `perac doctor` | Link | Audit link health across all 4 harnesses (`linked`, `missing`, `dangling`, `foreign`, `copy`, `drifted`, `orphan`), verify MCP registration and git hook, and repair mechanical issues with `--fix --apply`. |
| `perac check` | Validate | Validate workspace rules: frontmatter, `Use when` descriptions, `INDEX.md` target & description parity, harnesses, statuses, profiles, eval task/result references, cross-references, secrets, machine paths, `*.local.json`, and `.env` files. |
| `perac budget` | Budget | Estimate standing context token cost (`~4 chars/token` over `name: description`) per active asset and profile, detect Jaccard description overlaps (`>= 0.5`), and gate on `--max <tokens>`. |
| `perac route` | Route | Evaluate `evals/routes/*.md` against active asset descriptions using offline lexical scoring or an Ollama model (`--model <name>`), reporting accuracy, misses, confusion pairs, and optional `--min <0..1>` gate. |
| `perac eval` | Test | Validate eval tasks, run baseline vs. with-asset prompts through Ollama (`--model <name>`), grade pass criteria with an Ollama LLM-as-judge (`--judge <model>`, defaulting to `--model`), write structured results to `evals/results/`, and support manual human verdict override (`perac eval override <result> --verdict <keep|narrow|remove>`). |
| `perac usage` | Observe | Scan harness transcript logs (`claude`, `codex`, and available `cursor`/`gemini` logs) for recorded skill/agent tool calls, honouring `--days`, `--unused`, `--stale <duration>`, `--deprecated`, and `--strict`. |
| `perac prune` | Observe | Combine usage, eval evidence, and budget into a per-asset recommendation (`keep`, `narrow`, `deprecate`) with `--apply` to mark deprecated in `INDEX.md`. |
| `perac mcp` | Agent API | Embedded read-only stdio MCP server (JSON-RPC 2.0 over newline-delimited stdio) exposing 5 tools: `find_asset`, `read_asset`, `asset_budget`, `asset_changelog`, and `check_workspace`. |

## 6. First-Class Harness Adapters

Every harness implements one `HarnessAdapter` trait in `perac-core`:

| Harness | Default Root | Skills Target | Agents Target | MCP Config | Transcripts / Logs |
| --- | --- | --- | --- | --- | --- |
| `claude` | `~/.claude` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `~/.claude.json` (`mcpServers`) | `~/.claude/projects/**/*.jsonl` |
| `codex` | `~/.codex` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `~/.codex/config.toml` (`[mcp_servers.<name>]`) | `~/.codex/sessions/**/*.jsonl` |
| `cursor` | `~/.cursor` (or project `--dest`) | `rules/<name>.mdc` (generated & tracked with hash/drift check) | `rules/agent-<name>.mdc` (generated & tracked) | `~/.cursor/mcp.json` (`mcpServers`) | Best-effort / unsupported reported explicitly |
| `gemini` | `~/.gemini` | `skills/<name>` (dir link) | `agents/<name>.md` (file link) | `~/.gemini/settings.json` (`mcpServers`) | Best-effort / unsupported reported explicitly |

Notes on Cursor `.mdc` rules:
- Because Cursor requires YAML frontmatter (`description`, `globs`, `alwaysApply: false`), the Cursor adapter renders deterministic `.mdc` files with JSON-quoted YAML descriptions and tracks their content hash against the canonical workspace asset so `doctor` detects drift identically to copied files and `--fix --apply` regenerates them cleanly with backups.

## 7. Tauri v2 Desktop App (`apps/perac-desktop`)

The desktop app links directly against `perac-core` in Rust (no Node sidecar, no duplicated logic).

### OS Capabilities
- **System Tray:** Live health icon/status tooltip (OK / Drift / Check Errors), quick menu (`Open PerAc`, `Sync All Harnesses`, `Run Doctor`, `Quit`).
- **Background Watcher (`notify`):** Debounced filesystem watcher over `<workspace>` and configured harness roots; recomputes `check` + `doctor` summary in the background.
- **Native Notifications:** Fires throttled OS notifications when a harness link breaks/drifts, a workspace check fails, or a profile exceeds its configured token budget.

### Interactive Control-Plane Views (4 Views)
1. **Overview / Health:** Workspace path switcher, check findings ranked by severity, 4-harness link health cards with 1-click **Sync** / **Repair**, and context budget summary per profile.
2. **Catalogue & Profiles:** Filterable/searchable list of skills, agents, MCPs; inline `active` / `trial` / `deprecated` status switcher; profile membership checkboxes; token cost & overlap warnings; **Import Skill** dialog; **Open in Editor** action.
3. **Routing & Ollama Evals:** Select local Ollama model (auto-discovered via `/api/tags`), run routing suite with live accuracy & confusion matrix, run baseline vs. with-asset eval + LLM-as-judge grading, inspect side-by-side outputs, and manually override verdicts.
4. **Usage & Pruning:** Transcript usage counts and last-used dates, dead-weight candidates, prune scorecard (`keep` / `narrow` / `deprecate`), and 1-click deprecate + re-sync.

## 8. Explicit Non-Goals (Out of Scope for v1)

- Community skill marketplace, registry, ratings, or semver package publishing
- Multi-user live collaboration or CRDT editing
- Visual drag-and-drop pipeline builder
- Built-in markdown/code editor
- Mandatory skill pipeline chains (`flow`, `graph`, `pipeline: none` waivers) and prompt mining (`suggest`)
- Node.js or Bun runtime dependencies in the shipped CLI, MCP server, or desktop app

## 9. Repository Layout (Target State)

```text
PerAc/
├── Cargo.toml                  # Rust workspace manifest
├── crates/
│   ├── perac-core/             # Domain library (single source of truth)
│   └── perac-cli/              # `perac` binary (10 subcommands + `perac mcp`)
├── apps/
│   └── perac-desktop/          # Tauri v2 desktop shell + Vite/TypeScript UI
├── templates/
│   └── starter/                # Optional starter workspace (original 13 skills + agent + profiles)
├── docs/
│   ├── vision.md               # This document
│   └── superpowers/plans/      # Subsystem implementation plans
└── .github/workflows/ci.yml    # `cargo test`, `cargo clippy`, Tauri build check
```
