# PerAc report — design

Status: awaiting review before an implementation plan.

## Problem

PerAc only speaks in CLI text. `check`, `doctor`, `usage` and `evals` each print their
own lines, and what is true about the workspace is spread across four commands and
`INDEX.md`. Nothing shows the whole thing at once, and nothing shows it as a picture you
would actually want to look at.

## Decisions

- **Surface.** `node bin/perac report` writes a self-contained `report.html` that opens
  from disk; `node bin/perac serve` serves the same document on `127.0.0.1`. One renderer,
  two entry points, zero dependencies, no build step.
- **Centre of gravity.** The whole workspace, ranked: the one thing that needs attention
  first, then the rest.
- **Layouts.** The Signal layout (dark, dense, ranked) is the default. The Editorial
  layout (light, typographic) is the same document rendered with other CSS, selected with
  `--layout editorial`. A phone is a media query of the Signal layout, not a third page.
- **Rendering.** The server renders every section, including the catalogue table. A small
  client layer (~60-80 lines, inline) only filters and sorts the rows already in the DOM.
  With JavaScript off the page is complete; with it, search and filters work.
- **Sections.** Header stats, ranked findings, pipeline, eval coverage, catalogue.
- **Zero dependencies.** No template library, no bundler, no framework, plain string
  building and one `<style>` block.

## Non-goals

- No actions that write: the page never links, records, runs `--fix` or touches a harness.
- No auth, no network exposure: `serve` binds `127.0.0.1` and prints the URL.
- No second copy of the rules: the page reads `scripts/lib/checks.mjs`, it does not
  re-implement a rule.
- No new dependency, no client-side rendering, no framework.
- Not a replacement for `check --json`: editors and hooks keep the JSON verdict.

## Architecture

Read-only data → one snapshot → one document → two output paths.

| Module | Answers | Status |
| --- | --- | --- |
| `scripts/lib/checks.mjs` | every rule's finding, as data | new (rules move out of `check.mjs`) |
| `scripts/lib/pipeline.mjs` | the skill chain: successors, the one end, any strand | new |
| `scripts/lib/usage.mjs` | which assets the transcripts mention | new (walk moves out of `usage.mjs`) |
| `scripts/lib/report-data.mjs` | the snapshot the page draws | new |
| `scripts/lib/report.mjs` | the HTML for a snapshot and a layout | new |
| `scripts/report.mjs` | writes `report.html` | new |
| `scripts/serve.mjs` | serves the document on `127.0.0.1` | new |
| `scripts/check.mjs` | prints `checks.mjs` findings | shrinks to the runner |
| `scripts/usage.mjs` | prints `usage.mjs` findings | shrinks to the runner |

The rule that keeps this honest: **only `report-data.mjs` reads files for the page**, and
`report.mjs` is a pure function of the snapshot. A page that read the workspace itself
would drift from `perac check`; a pure renderer cannot.

### `checks.mjs`

The 16 rules and their names (`skills`, `agents`, `mcp`, `plugins`, `harnesses`,
`profiles`, `eval tasks`, `eval evidence`, `cross-references`, `pipeline`, `status`,
`eval coverage`, `secrets`, `machine paths`, `local overrides`, `env files`) move here
unchanged, including the `rule crashed` catch. `findings()` returns:

```js
{ assets: 17, problems: [], warnings: [], notes: [] }
```

Each entry keeps its current message string exactly. `check.mjs` becomes: call `findings()`,
print the problems, warnings and `✓ N asset(s) valid`; `--json` prints the same object it
prints today. The moving of these rules is the one risky change in this work, and the way
to prove it is to compare `check.mjs --json` byte-for-byte before and after.

### `pipeline.mjs`

`graph()` reads `Next in the pipeline: \`skills/<name>\`` from each `SKILL.md`, keeping
the current rule's behaviour: a path that does not exist is `cross-references`' finding
and is not followed here, more than one successor is a problem, exactly one end is
expected, and every member must reach that end. It returns:

```js
{ steps: [{ skill, next }], end, stranded: [], problems: [] }
```

The chain itself comes from `graph()`. `skills/librarian` is drawn beside the chain as
the router (it names no next step), labelled from its own description, and the report says
so, so the page never implies it is a step of the chain.

### `usage.mjs`

The transcript walk (Claude `~/.claude/projects`, Codex `~/.codex/sessions`, the
delegation and `Skill(...)` patterns, the `--days` cutoff) moves here so `usage` and
`report --usage` answer from one place. The page runs it only when asked, because it walks
the home directory and is slow.

## Sections

1. **Header stats** — assets, skills, harnesses, problems. From `catalog.assets()` and
   `harness-target.mjs`; the same numbers `check` prints.
2. **Ranked findings** — problems first, then warnings, then the closing notes, each with
   its rule name and message, and the file it names. Rank: a finding that stops a commit
   outranks one that does not; within a rank, file order. From `checks.findings()`.
3. **Pipeline** — the chain in order, `librarian` marked as the router, each step's
   successor and the harnesses its `INDEX.md` row claims, then anything that breaks the
   chain. From `pipeline.graph()` and `index.harnessesFor()`.
4. **Eval coverage** — each task and result with its `model` and `harness`, and whether an
   asset has a task, a result or an `evals: none` waiver. From `evidence.mjs`.
5. **Catalogue** — one row per asset: type, name, description, harnesses, status, and last
   mentioned when `--usage` was passed (otherwise `—`). From `catalog.assets()` and
   `index.rows()`.

## Client layer

- One `<script type="application/json" id="report-data">` holding only what filtering
  needs: `[{ type, name, status, harnesses }]`. The text stays server-rendered.
- The snapshot escapes `<` as `\u003c`, so a description can never close the script tag.
- The JavaScript is a search box, a type select and a status select that toggle `hidden`
  on the rendered `<tr>`s and update a count line, plus a sort by name or type. It never
  builds markup, never fetches, and never needs the network.

## Layouts

Both layouts share the snapshot and the section order; they differ only in CSS and in which
blocks are collapsed.

- **Signal** (default): a dark page. Header stats as four cards, ranked findings beside the
  pipeline card, the catalogue below. Below 720px the panels stack and the stats become a
  2×2 grid.
- **Editorial** (`--layout editorial`): a light page. One display headline, the findings as
  a numbered ledger, the pipeline as chips, eval coverage as one line, the catalogue below.

## CLI surface

```
node bin/perac report [--layout signal|editorial] [--out <path>] [--usage]
node bin/perac serve  [--layout signal|editorial] [--port <n>]
```

`report` writes `report.html` at the repo root by default and prints the path. `serve`
defaults to port 8787, prints `http://127.0.0.1:8787`, answers `GET /` by rendering the
snapshot per request with `Cache-Control: no-store` (so an edit is visible on reload, with
no watcher to keep alive), and answers 404 for anything else. Both declare a
`parseOrExit` spec; `--help` prints `usageText`.

## Errors

- **No `INDEX.md`**: the page still renders, with an empty catalogue, and carries the
  `INDEX.md is missing` finding from `checks.mjs`.
- **A rule that throws**: `checks.mjs` keeps `rule crashed (…)` as a problem, so the page
  shows a crashed rule rather than failing.
- **`report --out` unwritable**: exit 1 with the path, and no partial file — render fully,
  then write.
- **`serve` port taken**: exit 1 naming the port and the flag to change it.

## Verification

- `node scripts/check.mjs --json` compared before and after the rules move: identical output
  is the proof that the refactor changed nothing.
- `node --test scripts/lib/tests scripts/tests`, with new tests for `report.mjs`: escaping
  (`<`, `&`, `"`), a description containing `</script>`, an empty-findings snapshot
  rendering "0 problems", a stranded skill appearing in the pipeline section, and both
  layouts rendering a `<table>` with one row per asset from a fixture.
- `node bin/perac report` writes a file; `node bin/perac serve` answers 200 with the same
  bytes for `GET /`.
- By eye: the catalogue table is readable at 390px wide.

## Order of work

1. `checks.mjs` extraction, `--json` unchanged.
2. `pipeline.mjs` extraction, `check` unchanged.
3. `report-data.mjs` and `report.mjs` with the Signal layout.
4. `report.mjs` command, `bin/perac report`, `report.html` in `.gitignore`.
5. `serve.mjs` command, `bin/perac serve`.
6. Editorial layout.
7. `usage.mjs` extraction and the `--usage` catalogue column.
8. Tests for the renderer, then `check` and `--test`.

Each step lands with `check` and the tests passing; no step leaves two copies of a rule.

## Risks

- **The rule move is the risk.** Mitigated by the byte-for-byte `--json` comparison, and
  by keeping each message string unchanged.
- **Generated HTML in git.** `report.html` is written to the root and added to `.gitignore`
  in the same step that creates it.
- **Page drift.** Only `report-data.mjs` reads files; `report.mjs` takes a snapshot.
- **Zero dependencies.** String building is plain and its escaping is tested, because there
  is no template library to escape for us.

## Open questions

None blocking. `report.html` lives at the repo root, generated and gitignored, named above.
