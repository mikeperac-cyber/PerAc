# PerAc

Personal workspace for agent tooling: skills, sub-agents, MCP servers, plugins and the
harness config that loads them. This repo is the single source of truth; harnesses
(`~/.claude`, `~/.codex`, …) get linked to it instead of holding their own copies.

## Layout

| Path        | What lives there                                                          |
| ----------- | ------------------------------------------------------------------------- |
| `skills/`   | `<name>/SKILL.md` — reusable instructions + optional `scripts/`           |
| `agents/`   | `<name>.md` — sub-agent definitions with frontmatter                      |
| `mcp/`      | One folder per MCP server (TypeScript, stdio)                             |
| `plugins/`  | Bundles that group skills + agents + MCP servers under one name           |
| `harness/`  | Per-harness settings, hooks and instruction files                         |
| `docs/`     | Conventions and setup notes                                               |
| `scripts/`  | `new.mjs` (scaffold), `link.mjs` (wire into harnesses), `check.mjs` (lint) |
| `INDEX.md`  | Flat catalogue of everything in the repo                                  |

## Quick start

```bash
node scripts/new.mjs skill my-skill --description "Use when …"
node scripts/new.mjs agent my-agent
node scripts/new.mjs mcp my-server
node scripts/check.mjs                 # validate the tree
node scripts/link.mjs                  # dry run: what would be linked where
node scripts/link.mjs --apply          # create the links
```

## Adding something

1. Scaffold with `scripts/new.mjs <skill|agent|mcp|plugin> <name>` — it copies the
   matching `_template/`, fills in the name and appends a row to `INDEX.md`.
2. Edit the content. Keep `description` in the frontmatter specific: it is what the
   harness matches on when deciding whether to load the skill or delegate to the agent.
3. Run `node scripts/check.mjs`.
4. Commit.

Anything starting with `_` (such as `skills/_template/`) is skipped by the checker and
is not linked into a harness.

See [docs/conventions.md](docs/conventions.md) for naming and frontmatter rules, and
[docs/harness-setup.md](docs/harness-setup.md) for the linking flow.
