# PerAc Report Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a visual report of the whole PerAc workspace, as `node bin/perac report` writing a self-contained `report.html` and `node bin/perac serve` serving the same document on `127.0.0.1`.

**Architecture:** The rules move out of `scripts/check.mjs` into `scripts/lib/checks.mjs`, the pipeline graph into `scripts/lib/pipeline.mjs`, and the transcript walk into `scripts/lib/usage.mjs`, so the CLI and the page answer from one place. `scripts/lib/report-data.mjs` is the only module that reads files for the page; `scripts/lib/report.mjs` turns a snapshot into HTML and is pure. Two thin scripts, `report.mjs` and `serve.mjs`, wrap that renderer.

**Tech Stack:** Node 22 ESM, zero dependencies, `node --test`, no build step, hand-written HTML/CSS and one inline `<style>` block.

**Spec:** `docs/superpowers/specs/2026-12-03-perac-report-design.md`

## Global Constraints

- Zero dependencies: no package.json dependency, no bundler, no template library.
- `AGENTS.md`: scripts import `scripts/lib/*.mjs`; no script parses argv or reads frontmatter itself.
- `AGENTS.md`: do not commit, push or deploy unless asked. **Every commit step below is held until the user asks**; stop and report instead.
- Every `checks.mjs` message string stays byte-identical to today's, and `check.mjs --json` keeps its `{ ok, assets, problems, warnings, notes }` shape.
- `serve` binds `127.0.0.1` only, never `0.0.0.0`.
- `report.html` is generated and added to `.gitignore` in the step that creates it.
- A skill `description` still starts "Use when" and still equals its `INDEX.md` row.
- No new asset folders: no new skill, agent, MCP server or plugin, so `INDEX.md` gets no row.

## Review Focus

Five inputs and failures the spec implies and no rule guards today, most likely first:

1. A description containing `</script>` or `<script>` in `INDEX.md` — a reasonable person expects the page to render that text, not break the filter island. Test in Task 4.
2. `INDEX.md` missing, or an asset with no row — expected: the page still renders with a visible finding, not a crash or an empty page. Test in Task 4.
3. A skill naming two successors, or a cycle — expected: the pipeline section lists the strand and the page still renders. Test in Task 4.
4. `report --out` into a directory that does not exist — expected: a named error, exit 1, no partial file. Test in Task 5.
5. `&`, `"` and `'` in a description — expected: escaped in HTML and unchanged in the JSON island. Test in Task 4.

---

### Task 1: Move the check rules into `scripts/lib/checks.mjs`

**Files:**
- Create: `scripts/lib/checks.mjs`
- Modify: `scripts/check.mjs:1-454` (rules move out; runner stays)
- Test: `scripts/lib/tests/checks.test.mjs`

**Interfaces:**
- Consumes: `workspace.mjs` (`root`, `rel`, `frontmatter`, `list`, `readJson`), `catalog.mjs` (`exists`, `names`, `pathOf`), `lib/index.mjs`, `lib/profiles.mjs`, `lib/harness-target.mjs`, `lib/evidence.mjs` — all existing.
- Produces: `findings() → { assets: number, problems: string[], warnings: string[], notes: string[] }`, used by Task 3 and by `check.mjs`.

- [ ] **Step 1: Write the failing test**

```js
// scripts/lib/tests/checks.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import * as checks from "../checks.mjs";

test("findings() reports the workspace as data", () => {
  const result = checks.findings();
  assert.equal(typeof result.assets, "number");
  assert.ok(result.assets > 0);
  for (const key of ["problems", "warnings", "notes"]) {
    assert.ok(Array.isArray(result[key]), `${key} is an array`);
  }
  assert.deepEqual(result.problems, [], "the shipped workspace passes every rule");
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `node --test scripts/lib/tests/checks.test.mjs`
Expected: FAIL — `Cannot find module .../scripts/lib/checks.mjs`

- [ ] **Step 3: Move the rules**

Cut the sixteen rule functions, the `ctx` object and the `assetCount` computation out of `scripts/check.mjs` into `scripts/lib/checks.mjs` unchanged, and expose:

```js
export function findings() {
  const ctx = { problems: [], warnings: [], notes: [], assetCount, requireIndexed() {...} };
  for (const [name, run] of rules) {
    try { run(); } catch (error) { ctx.problems.push(`${name}: rule crashed (${error.message})`); }
  }
  return { assets: ctx.assetCount, problems: ctx.problems, warnings: ctx.warnings, notes: ctx.notes };
}
```

`check.mjs` keeps only the `--quiet`/`--json` reading, the `import { findings }` call and the printing, so it shrinks to the runner. Every message template is copied verbatim.

- [ ] **Step 4: Run the tests and the checker**

Run: `node --test scripts/lib/tests scripts/tests`
Expected: PASS, including the existing suite.

Run: `node scripts/check.mjs --json`
Expected: the same `ok`, `assets`, `problems`, `warnings`, `notes` values captured before Task 1 started.

- [ ] **Step 5: Commit (only when the user asks)**

```bash
git add scripts/lib/checks.mjs scripts/lib/tests/checks.test.mjs scripts/check.mjs
git commit -m "refactor: move the check rules into lib/checks.mjs"
```

---

### Task 2: Move the pipeline graph into `scripts/lib/pipeline.mjs`

**Files:**
- Create: `scripts/lib/pipeline.mjs`
- Modify: `scripts/check.mjs` (the `pipeline` rule now calls `graph()`)
- Test: `scripts/lib/tests/pipeline.test.mjs`

**Interfaces:**
- Consumes: `catalog.mjs` (`names`, `exists`), `workspace.mjs` (`root`).
- Produces: `graph() → { steps: [{ skill, next }], end: string | null, stranded: string[], problems: string[] }`, where `skill` and `next` are repo paths such as `skills/problem-frame` and `next` is `null` for the end. Used by Task 3 and by the `pipeline` rule.

- [ ] **Step 1: Write the failing test**

```js
// scripts/lib/tests/pipeline.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { graph } from "../pipeline.mjs";

test("graph() reads the chain as data", () => {
  const result = graph();
  assert.equal(result.end, "skills/review-triage");
  assert.deepEqual(result.stranded, []);
  assert.deepEqual(result.problems, []);
  const problemFrame = result.steps.find((step) => step.skill === "skills/problem-frame");
  assert.equal(problemFrame?.next, "skills/idea-diverge");
  for (const step of result.steps) {
    if (step.skill !== result.end) assert.ok(step.next, `${step.skill} names a next step`);
  }
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `node --test scripts/lib/tests/pipeline.test.mjs`
Expected: FAIL — `Cannot find module .../scripts/lib/pipeline.mjs`

- [ ] **Step 3: Move the graph**

Move the current rule's reading of `Next in the pipeline: \`skills/<name>\`` and its four checks into `graph()`, and return the same message strings in `problems`. `check.mjs`'s `pipeline` rule becomes:

```js
function pipeline() {
  for (const problem of graph().problems) ctx.problems.push(problem);
}
```

wired through `findings()` in `scripts/lib/checks.mjs`, so the rule name stays `pipeline` in `check.mjs`.

- [ ] **Step 4: Run the tests and the checker**

Run: `node --test scripts/lib/tests scripts/tests`
Expected: PASS.

Run: `node scripts/check.mjs`
Expected: `✓ N asset(s) valid`, 0 problems.

- [ ] **Step 5: Commit (only when the user asks)**

```bash
git add scripts/lib/pipeline.mjs scripts/lib/tests/pipeline.test.mjs scripts/lib/checks.mjs
git commit -m "refactor: read the pipeline graph in lib/pipeline.mjs"
```

---

### Task 3: Gather the snapshot in `scripts/lib/report-data.mjs`

**Files:**
- Create: `scripts/lib/report-data.mjs`
- Test: `scripts/lib/tests/report-data.test.mjs`

**Interfaces:**
- Consumes: `findings()` from Task 1, `graph()` from Task 2, `catalog.assets()`, `index.rows()`, `evidence.results()`, `harness-target.names`.
- Produces: `snapshot({ usage = false } = {}) → { stats, findings, pipeline, evals, catalogue }` with `stats = { assets, skills, harnesses, problems }`, `evals = [{ task, asset, recorded, model, harness }]`, and `catalogue = [{ type, name, path, description, harnesses, status, lastMentioned }]`. Consumed by Task 4.

- [ ] **Step 1: Write the failing test**

```js
// scripts/lib/tests/report-data.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { snapshot } from "../report-data.mjs";
import * as index from "../index.mjs";
import * as evidence from "../evidence.mjs";
import { findings } from "../checks.mjs";

test("snapshot() draws on the same data the commands print", () => {
  const data = snapshot();
  assert.equal(data.stats.assets, findings().assets);
  assert.equal(data.stats.problems, findings().problems.length);
  assert.equal(data.catalogue.length, index.rows().length);
  assert.equal(data.evals.length, evidence.results().length);
  for (const row of data.catalogue) {
    assert.ok(row.type && row.name && row.path, "a catalogue row names its asset");
    assert.ok(index.STATUSES.includes(row.status), `known status for ${row.path}`);
    assert.equal(row.lastMentioned, null, "no transcript scan unless asked");
  }
  assert.equal(data.pipeline.end, "skills/review-triage");
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `node --test scripts/lib/tests/report-data.test.mjs`
Expected: FAIL — `Cannot find module .../scripts/lib/report-data.mjs`

- [ ] **Step 3: Implement `snapshot()`**

Join `catalog.assets()` with the `INDEX.md` row per path for `harnesses` and `status`, take `findings()` and `graph()` as they are, and read `evidence.results()` for the eval section. This module is the only one in the page path that touches the filesystem.

- [ ] **Step 4: Run test to verify it passes**

Run: `node --test scripts/lib/tests/report-data.test.mjs`
Expected: PASS.

- [ ] **Step 5: Commit (only when the user asks)**

```bash
git add scripts/lib/report-data.mjs scripts/lib/tests/report-data.test.mjs
git commit -m "feat: gather the report snapshot in lib/report-data.mjs"
```

---

### Task 4: Render the document in `scripts/lib/report.mjs`

**Files:**
- Create: `scripts/lib/report.mjs`
- Test: `scripts/lib/tests/report.test.mjs`

**Interfaces:**
- Consumes: the `snapshot()` shape from Task 3 (fixtures build it by hand).
- Produces: `render(data, { layout = "signal" } = {}) → string` and `escapeHtml(value) → string`. Consumed by Tasks 5, 6 and 7.

- [ ] **Step 1: Write the failing tests**

```js
// scripts/lib/tests/report.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { escapeHtml, render } from "../report.mjs";

const data = (over = {}) => ({
  stats: { assets: 2, skills: 1, harnesses: 2, problems: 0 },
  findings: { problems: [], warnings: [], notes: [] },
  pipeline: { steps: [{ skill: "skills/a", next: null }], end: "skills/a", stranded: [], problems: [] },
  evals: [{ task: "t", asset: "skills/a", recorded: "2026-12-03", model: "m", harness: "codex" }],
  catalogue: [
    { type: "skill", name: "a", path: "skills/a", description: "Use when A.</script>", harnesses: null, status: "active", lastMentioned: null },
    { type: "agent", name: "b", path: "agents/b.md", description: "Use when B & \"C\".", harnesses: ["claude"], status: "trial", lastMentioned: null },
  ],
  ...over,
});

test("escapeHtml escapes text that becomes markup", () => {
  assert.equal(escapeHtml('<a href="x">&\'</a>'), "&lt;a href=&quot;x&quot;&gt;&amp;&#39;&lt;/a&gt;");
});

test("a description containing </script> cannot close the filter island", () => {
  const html = render(data());
  const island = html.match(/<script type="application\/json" id="report-data">([\s\S]*?)<\/script>/);
  assert.ok(island, "the island exists");
  assert.doesNotMatch(island[1], /<\/script/i);
  assert.equal(JSON.parse(island[1]).length, 2);
});

test("both layouts render one table row per asset", () => {
  for (const layout of ["signal", "editorial"]) {
    const html = render(data(), { layout });
    assert.match(html, /<!doctype html>/i);
    assert.equal(html.match(/<tr class="asset"/g)?.length, 2, `${layout} rows`);
    assert.match(html, new RegExp(`layout-${layout}`));
  }
});

test("an empty findings list reads as zero problems", () => {
  assert.match(render(data()), /0 problems/);
});

test("a stranded skill is listed, not hidden", () => {
  const html = render(data({ pipeline: { steps: [{ skill: "skills/a", next: "skills/a" }], end: null, stranded: ["skills/a"], problems: ["skills/: never reaches the end"] } }));
  assert.match(html, /skills\/a/);
  assert.match(html, /never reaches the end/);
});

test("an empty catalogue still renders, with the finding", () => {
  const html = render(data({ catalogue: [], findings: { problems: ["INDEX.md is missing"], warnings: [], notes: [] } }));
  assert.match(html, /INDEX\.md is missing/);
  assert.equal(html.includes('class="asset"'), false);
});

test("the page offers search and carries filter data on every row", () => {
  const html = render(data());
  assert.match(html, /<input[^>]+id="filter-search"/);
  assert.match(html, /<select[^>]+id="filter-type"/);
  assert.match(html, /<select[^>]+id="filter-status"/);
  assert.match(html, /<tr class="asset" data-type="skill" data-status="active">/);
  assert.match(html, /id="filter-script"/);
});
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `node --test scripts/lib/tests/report.test.mjs`
Expected: FAIL — `Cannot find module .../scripts/lib/report.mjs`

- [ ] **Step 3: Implement `escapeHtml` and `render`**

`escapeHtml` replaces `&`, `<`, `>`, `"`, `'` in that order. `render` builds the five sections in the spec's order; the catalogue table is server-rendered with `class="asset"` on each `<tr>`; the JSON island holds only `{ type, name, status, harnesses }` per row with `<` written as `\u003c`; one `<style>` block carries both layouts, selected by a `layout-signal` or `layout-editorial` class on `<html>`. The inline filter script (`id="filter-script"`) reads the search box and the type and status selects, toggles `hidden` on `tr.asset`, updates a count line, and sorts rows by name or type; it never builds markup and never fetches. `render` is a pure function of `data`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `node --test scripts/lib/tests/report.test.mjs`
Expected: PASS.

- [ ] **Step 5: Commit (only when the user asks)**

```bash
git add scripts/lib/report.mjs scripts/lib/tests/report.test.mjs
git commit -m "feat: render the workspace report from a snapshot"
```

---

### Task 5: Add `node bin/perac report`

**Files:**
- Create: `scripts/report.mjs`
- Modify: `bin/perac:11-19` (`COMMANDS` gains `report`), `README.md` (quick start), `AGENTS.md` (after-a-change list), `.gitignore`
- Test: `scripts/tests/commands.test.mjs`

**Interfaces:**
- Consumes: `snapshot()` (Task 3), `render()` (Task 4), `parseOrExit` from `lib/cli.mjs`.
- Produces: `node bin/perac report [--layout signal|editorial] [--out <path>] [--usage]`, writing `report.html` and printing its path.

- [ ] **Step 1: Write the failing test**

```js
// in scripts/tests/commands.test.mjs, with this once at the top of the file:
// const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
test("perac report writes a self-contained document", () => {
  const out = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "perac-report-")), "report.html");
  const run = spawnSync(process.execPath, [path.join(root, "bin", "perac"), "report", "--out", out], { encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
  assert.match(fs.readFileSync(out, "utf8"), /^<!doctype html>/i);
  assert.match(run.stdout, /report\.html|\.html/);
});

test("perac report refuses a path it cannot write", () => {
  const out = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "perac-report-")), "missing", "report.html");
  const run = spawnSync(process.execPath, [path.join(root, "bin", "perac"), "report", "--out", out], { encoding: "utf8" });
  assert.equal(run.status, 1);
  assert.match(run.stderr, /report\.html/);
  assert.equal(fs.existsSync(out), false);
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `node --test scripts/tests/commands.test.mjs`
Expected: FAIL — `error: unknown command "report"`

- [ ] **Step 3: Implement the command and register it**

`scripts/report.mjs` declares `SPEC = { name: "scripts/report.mjs", summary: "Write the workspace report as one HTML file.", flags: ["usage"], options: { layout: { label: "<signal|editorial>", default: "signal" }, out: { label: "<path>", default: "report.html" } } }`, rejects a layout other than the two, renders fully before writing, prints the path it wrote, and on an unwritable path exits 1 naming the path with no file written. Add `report: "report.mjs"` to `COMMANDS` in `bin/perac`, add `report` and `serve` to the README quick start and to the `AGENTS.md` after-a-change list, and add `report.html` to `.gitignore`.

- [ ] **Step 4: Run tests and the checker**

Run: `node --test scripts/lib/tests scripts/tests && node scripts/check.mjs`
Expected: PASS, `✓ N asset(s) valid`.

- [ ] **Step 5: Commit (only when the user asks)**

```bash
git add scripts/report.mjs bin/perac README.md AGENTS.md .gitignore scripts/tests/commands.test.mjs
git commit -m "feat: add bin/perac report for the workspace HTML page"
```

---

### Task 6: Add `node bin/perac serve`

**Files:**
- Create: `scripts/serve.mjs`
- Modify: `bin/perac` (`COMMANDS` gains `serve`), `README.md`
- Test: `scripts/tests/commands.test.mjs`

**Interfaces:**
- Consumes: `snapshot()` and `render()` from Tasks 3 and 4.
- Produces: `node bin/perac serve [--layout signal|editorial] [--port <n>]`, printing `http://127.0.0.1:<port>`, answering `GET /` with `text/html` and `Cache-Control: no-store`, and 404 for anything else.

- [ ] **Step 1: Write the failing test**

```js
// in scripts/tests/commands.test.mjs (same `root` as Task 5)
test("perac serve answers the document on loopback", async () => {
  const child = spawn(process.execPath, [path.join(root, "scripts", "serve.mjs"), "--port", "0"], { encoding: "utf8" });
  const url = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("no URL printed")), 10_000);
    child.stdout.on("data", (chunk) => {
      const match = String(chunk).match(/http:\/\/127\.0\.0\.1:\d+/);
      if (match) { clearTimeout(timer); resolve(match[0]); }
    });
  });
  try {
    const page = await fetch(url);
    assert.equal(page.status, 200);
    assert.match(page.headers.get("content-type"), /text\/html/);
    assert.match(await page.text(), /<!doctype html>/i);
    assert.equal((await fetch(`${url}/nope`)).status, 404);
  } finally {
    child.kill();
  }
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `node --test scripts/tests/commands.test.mjs`
Expected: FAIL — `error: unknown command "serve"`

- [ ] **Step 3: Implement the server**

`scripts/serve.mjs` renders the snapshot per request (so an edit shows on reload with no watcher), sets `Cache-Control: no-store`, binds `127.0.0.1`, prints the URL with the actual bound port (`--port 0` included), answers 404 otherwise, and exits 1 naming the port when it is taken. Register `serve: "serve.mjs"` in `COMMANDS`.

- [ ] **Step 4: Run tests and the checker**

Run: `node --test scripts/lib/tests scripts/tests && node scripts/check.mjs`
Expected: PASS.

- [ ] **Step 5: Commit (only when the user asks)**

```bash
git add scripts/serve.mjs bin/perac README.md scripts/tests/commands.test.mjs
git commit -m "feat: add bin/perac serve for the live report"
```

---

### Task 7: Add the Editorial layout

**Files:**
- Modify: `scripts/lib/report.mjs` (the `editorial` branch of the stylesheet and its sections)
- Test: `scripts/lib/tests/report.test.mjs`

**Interfaces:**
- Consumes: the same `render(data, { layout })` signature from Task 4.
- Produces: no new export; `layout: "editorial"` keeps the same section order and the same `class="asset"` rows.

- [ ] **Step 1: Write the failing test**

```js
test("the editorial layout keeps the sections and the rows", () => {
  const html = render(data(), { layout: "editorial" });
  for (const heading of ["Needs attention", "Pipeline", "Eval coverage", "Catalogue"]) {
    assert.match(html, new RegExp(heading));
  }
  assert.match(html, /layout-editorial/);
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `node --test scripts/lib/tests/report.test.mjs`
Expected: FAIL — the editorial layout does not exist yet

- [ ] **Step 3: Add the layout**

Add the editorial stylesheet branch and the numbered ledger, the chip row and the one-line coverage rule from the design artifact's board B, sharing every section and the table with the Signal layout.

- [ ] **Step 4: Run tests to verify they pass**

Run: `node --test scripts/lib/tests/report.test.mjs`
Expected: PASS.

- [ ] **Step 5: Commit (only when the user asks)**

```bash
git add scripts/lib/report.mjs scripts/lib/tests/report.test.mjs
git commit -m "feat: add the editorial report layout"
```

---

### Task 8: Move the transcript walk into `scripts/lib/usage.mjs`

**Files:**
- Create: `scripts/lib/usage.mjs`
- Modify: `scripts/usage.mjs` (the walk and the patterns move out), `scripts/lib/report-data.mjs` (`usage: true` fills `lastMentioned`), `scripts/report.mjs` (the `--usage` flag)
- Test: `scripts/lib/tests/usage.test.mjs`

**Interfaces:**
- Consumes: `catalog.names`, `workspace.root`.
- Produces: `scan({ days = 0, source = "all" } = {}) → { files, lines, rows: [{ type, name, count, first, last }] }`, used by `usage.mjs` and by `snapshot({ usage: true })`.

- [ ] **Step 1: Write the failing test**

```js
// scripts/lib/tests/usage.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { scan } from "../usage.mjs";

test("scan() returns the transcript walk as data", () => {
  const result = scan({ days: 0, source: "all" });
  assert.equal(typeof result.files, "number");
  assert.equal(typeof result.lines, "number");
  assert.ok(Array.isArray(result.rows));
  for (const row of result.rows) {
    assert.ok(["skill", "agent"].includes(row.type));
    assert.ok(row.count > 0);
  }
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `node --test scripts/lib/tests/usage.test.mjs`
Expected: FAIL — `Cannot find module .../scripts/lib/usage.mjs`

- [ ] **Step 3: Move the walk**

Move the `SOURCES` walk, the `patternsFor` markers, the `--days` cutoff and the counting into `scan()` unchanged; `usage.mjs` keeps its flags and printing and calls `scan()`. `snapshot({ usage: true })` maps `scan().rows` onto `catalogue[].lastMentioned`, and `report --usage` passes it through. `--usage` is off by default because the walk reads the home directory.

- [ ] **Step 4: Run tests and the checker**

Run: `node --test scripts/lib/tests scripts/tests && node scripts/check.mjs && node scripts/evals.mjs --check`
Expected: PASS.

- [ ] **Step 5: Commit (only when the user asks)**

```bash
git add scripts/lib/usage.mjs scripts/usage.mjs scripts/lib/report-data.mjs scripts/report.mjs scripts/lib/tests/usage.test.mjs
git commit -m "refactor: read the transcript walk in lib/usage.mjs"
```

---

## Verification at the end of the plan

```bash
node --test scripts/lib/tests scripts/tests
node scripts/check.mjs
node scripts/check.mjs --json
node scripts/evals.mjs --check
node bin/perac report
node bin/perac serve
```

Then in a browser: the catalogue table at 390px wide, both layouts, and search plus type filtering with JavaScript on.
