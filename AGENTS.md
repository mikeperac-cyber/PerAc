# AGENTS.md

Rules for an agent working **in** this repository.

## What this is

PerAc is a zero-Node Rust workspace (`edition = "2024"`, `rustc >= 1.85`) providing a local-first control plane and harness manager for personal agent tooling:

- `crates/perac-core/`: pure domain library and single source of truth for workspace parsing, validation (`checks`), context budgeting (`budget`), 4-harness sync & health (`harness`, `link_state`, `sync`, `doctor`), transcript usage & pruning (`usage`, `prune`), Ollama & OpenAI-compatible routing & LLM-as-judge evals (`provider`, `route`, `evals`), health-score & workflow guidance (`guide`), self-evolution & transcript gap mining (`evolve`), plugin bundle management (`plugins`), asset scaffolding (`scaffold`), embedded stdio MCP server (`mcp`), and starter workspace materialization (`starter`).
- `crates/perac-cli/`: thin `perac` binary (`13` subcommands) containing only CLI parsing (`clap`), exit codes (`0` ok, `1` check/gate/runtime failure, `2` CLI usage error), and human/JSON formatting.
- `apps/perac-desktop/`: Tauri v2 desktop application (`src-tauri/` Rust shell with tray, background filesystem watcher, and Tauri commands calling `perac-core` directly; `src/` React/TypeScript/Vite frontend with Overview, Guidance & Evolution, Catalogue, Routing & Evals, and Usage & Pruning views, Command Palette, and Settings Modal).
- `templates/starter/`: optional starter workspace bundled into `perac-core` at compile time (`crates/perac-core/build.rs`) and materialized by `perac init --starter`.
- `docs/vision.md`: product vision and architecture specification.

## Architecture & safety rules

- **Single source of truth:** Never duplicate domain logic in `crates/perac-cli` or `apps/perac-desktop`. Put domain rules and data transformations in `crates/perac-core` and call them from thin presentation layers.
- **Zero Node.js / Bun runtime dependency:** `perac` CLI and `perac mcp` must remain pure compiled Rust binaries.
- **Dry-run by default:** `init` (hooks & harness sync), `sync`, `doctor --fix`, and `prune` must never mutate harness files, git config, or `INDEX.md` without `--apply`, and replacements must preserve timestamped `.bak-*` backups.
- **Strict `--json` stdout:** Under `--json`, emit only valid JSON to `stdout` and send diagnostics/progress/gate notices to `stderr`.
- **Path confinement & hygiene:** Confine all workspace-relative reads/writes with `Workspace::confine`. Never commit secrets, machine-specific absolute paths, or `*.local.json`.
- **Starter workspace parity:** If modifying `templates/starter/`, keep every skill/agent/profile/eval valid (`Use when …` descriptions, `INDEX.md` parity, valid `Harnesses` and `Status`, and eval task or `evals: none`) and verify with `perac --workspace templates/starter check`.
- **No unrequested git mutations:** Do not commit, push, or deploy unless asked.

## After a change

Run all checks after edits and report what actually ran and its exit status:

```bash
pnpm --dir apps/perac-desktop test
pnpm --dir apps/perac-desktop build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

On Linux, building `perac-desktop` (or `--workspace`) requires Tauri v2 system libraries (`libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libssl-dev`, `patchelf`); CLI-only checks can target `-p perac-core -p perac-cli`.

On Windows PowerShell 5.1, initialize MSVC first when invoking Cargo:

```powershell
cmd /c '"C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat" && cargo ...'
```
