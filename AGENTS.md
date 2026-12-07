# AGENTS.md

Rules for an agent working **in** this repo. For using these assets from another project,
read `harness/codex/AGENTS.md` instead — that is the sample pointing a project at this
repo's `skills/`, `agents/` and `mcp/`.

## What this is

One source of truth for personal agent tooling: `skills/`, `agents/`, `mcp/`, `plugins/`,
`profiles/`, `harness/`, `evals/` and `docs/`, catalogued in `INDEX.md`. Harnesses link to
these folders; they do not keep copies.

## Before changing anything

1. Read `INDEX.md` — one row per asset, with the description the harness routes on.
2. Read `docs/conventions.md` for names, frontmatter, layout and the shared modules, and
   `docs/harness-setup.md` for how assets reach a harness.

## Rules

- Add an asset with `node scripts/new.mjs <skill|agent|mcp|plugin> <name>` so `INDEX.md`
  gets its row. Do not hand-write a row that disagrees with the folder, and keep the
  `Harnesses` cell to names that exist (`claude`, `codex`) or `—` for any.
- Scripts do not parse argv or read frontmatter themselves: import `scripts/lib/*.mjs`
  (the table in `docs/conventions.md` lists what each module answers).
- Never commit secrets, machine-specific absolute paths, or `*.local.json`. `check.mjs`
  enforces all three.
- A skill's `description` is a routing signal: start it with "Use when …". It lives in
  the frontmatter, and the `INDEX.md` row repeats it; `check.mjs` fails when they differ.
- An asset with no eval task needs an explicit waiver: `evals: none` in its frontmatter,
  or `evals/tasks/<name>.md`. A silence is a problem, a waiver is a decision.
- `INDEX.md` has a `Status` column: `active`, `trial` or `deprecated`. Retire with a
  status change, not a deletion, and see `node scripts/usage.mjs --deprecated`.
- Do not commit, push or deploy unless asked.

## After a change

```bash
node --test scripts/lib/tests scripts/tests   # unit + integration
node scripts/check.mjs                       # rules, index, links, secrets, paths
node scripts/evals.mjs --check               # eval task and result references
node scripts/report.mjs                       # the page: stats, findings, pipeline, catalogue
```

`node bin/perac <command>` runs the same scripts; `check.mjs --json` is the same
verdict for a tool. `node bin/perac init` links the assets and turns on the pre-commit
hook, which runs `check --quiet` on commit.

Report what actually ran and its exit status. A check you could not run is a limitation,
not a pass.
