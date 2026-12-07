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
| `profiles/` | Named subsets of the workspace, one per kind of project                   |
| `harness/`  | Per-harness settings, hooks and instruction files                         |
| `hooks/`    | The `pre-commit` hook: `check --quiet` before a commit                    |
| `evals/`    | Tasks + results for checking that an asset actually helps                 |
| `docs/`     | Conventions and setup notes                                               |
| `scripts/`  | Scaffold, link, check, doctor, harness merge, MCP test, usage, evals,     |
|             | routing, budget, mining, pruning, export, flow, history                   |
| `bin/`      | `perac` — one entry point for every script                                |
| `INDEX.md`  | Flat catalogue of everything in the repo                                  |

Node 22 or newer — the version CI runs, pinned in `.nvmrc`. There is nothing to
install: no `package.json`, and every script is plain ESM importing only `node:*`.

## Quick start

```bash
node scripts/new.mjs skill my-skill --description "Use when …"
node scripts/new.mjs agent my-agent
node scripts/new.mjs mcp my-server
node scripts/check.mjs                 # validate the tree
node bin/perac check                   # the same commands, one entry point
node scripts/check.mjs --json          # findings as JSON, for an editor or hook
node scripts/link.mjs                  # dry run: what would be linked where
node scripts/link.mjs --apply          # create the links
node scripts/doctor.mjs                # check the links are healthy
node scripts/link.mjs --import         # dry run: adopt existing ~/.claude assets
node scripts/link.mjs --profile build  # link only what a profile lists
node scripts/link.mjs --target codex    # link into ~/.codex instead of ~/.claude
node bin/perac init --apply            # link, enable the pre-commit hook, verify
node scripts/harness.mjs diff claude    # what differs from the canonical config
node scripts/mcp-test.mjs              # handshake each MCP server
node scripts/mcp-test.mjs --register   # dry run: register them with a harness
node scripts/usage.mjs                 # which assets the logs record as loaded
node scripts/usage.mjs --unused        # assets with no recorded use, and their evidence
node scripts/usage.mjs --unused --stale 90d   # not used in the last 90 days
node scripts/usage.mjs --unused --strict      # exit 1 while an active asset is unused
node scripts/evals.mjs                 # list + validate eval tasks
node scripts/evals.mjs run <task> --prepare   # write both prompts, call no model
node scripts/evals.mjs run <task> --model sonnet   # the baseline and with-asset runs
node scripts/evals.mjs record <task>   # record a baseline and a with-asset run
node scripts/find.mjs "release notes"  # rank the catalogue against a task (--json)
node scripts/route.mjs                 # do the descriptions route prompts to the right asset?
node scripts/route.mjs --model haiku   # the same cases, routed by a model in one call
node scripts/budget.mjs                # context the descriptions cost, and near-duplicates
node scripts/budget.mjs --profile build --max 800   # exit 1 over the budget
node scripts/suggest.mjs               # recurring prompts no asset covers: candidate skills
node scripts/prune.mjs                 # keep / narrow / deprecate per asset (--apply writes it)
node scripts/changelog.mjs code-review # the commits that changed an asset (--since <ref>)
node scripts/export.mjs cursor         # the skills as Cursor rules (agents-md, gemini too)
node scripts/flow.mjs new login-rework # a folder of step files for one run of the pipeline
node scripts/flow.mjs status login-rework   # where that run has got to
node scripts/index.mjs --check         # do the INDEX rows match the assets?
node scripts/index.mjs --fix           # rewrite descriptions, append missing rows
node scripts/graph.mjs --mermaid       # the pipeline as a diagram (--dot, --json)
node scripts/report.mjs                # write report.html: the whole workspace, ranked
node scripts/report.mjs --layout editorial  # the same page, as a light editorial
node scripts/report.mjs --usage        # also scan the transcripts for last use
node scripts/report.mjs --links        # also read the harness link state (machine-specific)
node scripts/report.mjs --json         # the snapshot alone, for a committed baseline
node scripts/report.mjs --baseline last.json   # the same page, plus what changed since
node scripts/serve.mjs                 # the same page on http://127.0.0.1:8787
node scripts/serve.mjs --usage --links # the live page, machine data scanned once
                                       # filter with /?q=review&status=active
node scripts/doctor.mjs --backups      # what link/import replaced, and when
node scripts/doctor.mjs --fix          # what it can repair; add --apply to do it
node scripts/usage.mjs --deprecated    # assets marked deprecated, and their usage
node --test scripts/lib/tests scripts/tests   # unit + integration tests
```

## Adding something

1. Scaffold with `scripts/new.mjs <skill|agent|mcp|plugin> <name>` — it copies the
   matching `_template/`, fills in the name and appends a row to `INDEX.md`.
2. Edit the content. Keep `description` in the frontmatter specific: it is what the
   harness matches on when deciding whether to load the skill or delegate to the agent.
3. Run `node scripts/check.mjs`.
4. If you changed `scripts/lib/` or `scripts/`, run `node --test scripts/lib/tests scripts/tests`.
5. If you changed a skill, run its eval: `node scripts/evals.mjs run <task> --model <name>`
   (or `sheet <task>` by hand), grade the two outputs, then `record <task>`. With no task
   yet, add `evals: none` to the frontmatter: a waiver you wrote beats a gap nobody noticed.
6. Commit — `node bin/perac init` turns on the `pre-commit` hook, which runs `check --quiet`.

Anything starting with `_` (such as `skills/_template/`) is skipped by the checker and
is not linked into a harness.

An agent working **in** this repo should read [AGENTS.md](AGENTS.md) first. See
[docs/conventions.md](docs/conventions.md) for naming and frontmatter rules,
[docs/harness-setup.md](docs/harness-setup.md) for the linking, profile and merge flow, and
[evals/README.md](evals/README.md) for how an asset proves it helps.
