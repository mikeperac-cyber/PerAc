# Conventions

## Names

- Lowercase, digits and hyphens only: `pdf-tools`, `release-notes`.
- A name must be unique across its own folder type. Skills are folders, agents are files,
  MCP servers are folders, plugins are folders.
- Prefix with `_` for anything that is not a real asset (`_template`). The checker skips
  those names and `link.mjs` never links them.

## Descriptions

`description` is the routing signal — the harness reads it to decide whether to load the
skill or delegate to the agent. Write it as one sentence that names the trigger:

> Use when reviewing a diff for security problems before merging.

Not:

> Security stuff.

## Frontmatter

Skills (`skills/<name>/SKILL.md`):

```yaml
---
name: <folder name>
description: Use when …
evals: none      # optional: waiver until the skill has an eval task or result
pipeline: none   # optional: the skill is deliberately outside the skill chain
---
```

Agents (`agents/<name>.md`):

```yaml
---
name: <file name without .md>
description: Use when …
tools: Read, Grep, Glob, Bash   # optional allowlist
model: inherit                  # optional
---
```

MCP servers have no frontmatter; identity comes from `package.json` (`name`,
`version`) and the exported server name in `src/index.ts`.

Plugins (`plugins/<name>/plugin.json`) carry `name`, `version`, `description`, plus
lists of the skills, agents and MCP servers they bundle, using repo-relative paths.

## Harnesses

The last `INDEX.md` column says which harnesses load an asset:

- `—` (or an empty cell) — any harness, including one added later.
- `claude, codex` — only those two.

`link.mjs` skips an asset the target does not claim (and says so), `doctor.mjs` does not
report it as missing, and `check.mjs` rejects a name that is not a harness in
`scripts/lib/harness-target.mjs`. A `plugin.json` `harnesses` list means the same thing.

Mark an asset for one harness only when it depends on that harness's tools or file
layout — an ordinary prose skill belongs to every harness.

## Versioning

- `plugin.json` and MCP `package.json` use semver. Bump when the tool's behaviour or
  inputs change, not for doc edits.
- Everything else is versioned by git.

## Content layout

- `SKILL.md` stays short. Long reference material goes in `skills/<name>/references/`,
  runnable helpers in `skills/<name>/scripts/`.
- Scripts inside an asset take paths relative to the asset folder and should not assume
  the repo root or an absolute machine path.
- Never commit real API keys, tokens, machine-specific absolute paths (a home directory
  such as a Windows profile path or `/Users/<name>/`, `/home/<name>/`), or `*.local.json`.
  `check.mjs` fails on all three; local overrides belong in gitignored `*.local.json`.

## Shared modules

Scripts do not each parse argv or read frontmatter. `scripts/lib/` holds the shared
reading of the workspace:

| Module | Answers |
| --- | --- |
| `workspace.mjs` | repo root, asset listing, frontmatter, JSON |
| `catalog.mjs` | what an asset type is, whether a name exists, its path and description |
| `index.mjs` | INDEX.md rows, formatting a row and re-laying the table, exact path membership, which harnesses a row claims, its status |
| `link-create.mjs` | creating one link: symlink, then hardlink, then copy |
| `profiles.mjs` | which assets a profile selects, which references are broken |
| `harness-target.mjs` | where each harness keeps skills, agents, config and MCP servers |
| `link-state.mjs` | what is actually at a harness link path |
| `hook.mjs` | whether the pre-commit hook is enabled, and what to do about it |
| `cli.mjs` | argv parsing, usage text and usage errors |
| `evidence.mjs` | which eval results exist, which tasks have none |
| `evals-run.mjs` | the argv for one eval run, and where its output is written |
| `checks.mjs` | the workspace rules as data, and the findings `check.mjs` prints |
| `pipeline.mjs` | the skill chain: who follows whom, its one end, which skills waive out |
| `report-data.mjs` | the snapshot the report page draws |
| `report.mjs` | the report page: one snapshot, two layouts |
| `usage.mjs` | which assets the transcript tool calls record as loaded, and which transcripts exist |
| `text.mjs` | word tokens, overlap between two texts, a token estimate, a duration like `90d` |
| `search.mjs` | rank assets against a free-text query |
| `route.mjs` | routing cases, the question a model is asked, scoring an answer |
| `budget.mjs` | what the descriptions cost in context, per profile, and which overlap |
| `suggest.mjs` | the prompts typed in transcripts, grouped, set against the catalogue |
| `prune.mjs` | one keep / narrow / deprecate verdict per asset from use, evals and profiles |
| `export.mjs` | skills rendered for another harness: Cursor rules, `AGENTS.md`, `GEMINI.md` |
| `flow.mjs` | the files of one pipeline run, in chain order, and where it has got to |
| `changelog.mjs` | the commits that changed an asset |

A script declares its flags beside its logic and imports these; it does not carry a
private copy. Unit tests live in `scripts/lib/tests/` for these modules and in
`scripts/tests/` for the scripts themselves; run both with
`node --test scripts/lib/tests scripts/tests`.

## INDEX.md

Every skill, agent, MCP server and plugin needs a row in `INDEX.md`; `scripts/check.mjs`
reports anything missing and `scripts/new.mjs` adds the row for you. A profile or an eval
task may also have a row — the checker does not require one.
A skill names the next step in the pipeline by path (`skills/idea-diverge`) so a rename
is caught by the checker instead of breaking the chain silently. The checker also reads
that ordering as data: one successor per skill, one end, and every skill either reaching
that end or declaring `pipeline: none`.

The row's `What it's for` cell is the frontmatter `description` repeated, not a second
summary: check fails when the two differ, because the harness routes on the frontmatter
and a human reads the row.

The `Status` column is `active`, `trial` or `deprecated`. Retiring an asset is a status
change (reversible), not a deletion, and `check.mjs` fails when a profile still selects
a deprecated asset. `scripts/usage.mjs --deprecated` reports whether one is still used.

## Profiles and evals

- `profiles/<name>.json` lists the names of skills, agents and MCP servers one kind of
  project should load; `"*"` means everything. A name that does not exist is a problem,
  not a silent no-op.
- `evals/tasks/<name>.md` names one asset in its `asset:` frontmatter, and needs a
  `## Prompt` and a `## Pass criteria` section. Criteria are observable, and one task
  tests one asset.
- A skill change should come with an eval result, not just a diff: `node scripts/evals.mjs
  run <task> --model <name>` writes both runs to `evals/runs/` (gitignored), and
  `node scripts/evals.mjs record <task>` records the graded verdict after you read them. Results live in `evals/results/` and name the
  asset in their frontmatter; `check.mjs` names the gap once at the end of a run, and
  `--quiet` (what the edit hook runs) leaves it out.
- An asset with no eval task needs an explicit waiver (`evals: none` in its frontmatter),
  which `check.mjs` requires: no task, result or waiver is a problem, not a silence.
- A result records the `model:` and `harness:` it was run with. Two wins only keep the
  asset when both runs used the same model in the same harness; anything else is not
  comparable, and `check.mjs` rejects a result without them.
- Two clean wins keep the asset. Two losses mean rewriting its `description` (usually the
  routing signal is wrong, not the content) or removing the asset.
