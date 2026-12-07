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

test("a description is escaped where the table renders it", () => {
  const html = render(data());
  assert.match(html, /Use when A\.&lt;\/script&gt;/);
  assert.equal(html.includes("Use when A.</script>"), false, "markup in a description stays text");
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

test("the eval section says how much of the surface is recorded", () => {
  const html = render(data({ evalTasks: 3, evalsUnrecorded: ["t2", "t3"] }));
  assert.match(html, /1 recorded result of 3 tasks/);
  assert.match(html, /Awaiting a first result: t2, t3/);
});

test("a stranded skill is listed, not hidden", () => {
  const html = render(data({ pipeline: { steps: [{ skill: "skills/a", next: "skills/a" }], end: null, stranded: ["skills/a"], problems: ["skills/: never reaches the end"] } }));
  assert.match(html, /skills\/a/);
  assert.match(html, /never reaches the end/);
});

test("an empty catalogue still renders, with the finding", () => {
  const html = render(
    data({
      catalogue: [],
      findings: {
        problems: ["INDEX.md is missing"],
        warnings: [],
        notes: [],
        details: [{ rule: "index", severity: "problem", message: "INDEX.md is missing" }],
      },
    }),
  );
  assert.match(html, /INDEX\.md is missing/);
  assert.equal(html.includes('class="asset"'), false);
});

test("the editorial layout keeps the sections and the rows", () => {
  const html = render(data(), { layout: "editorial" });
  for (const heading of ["Needs attention", "Pipeline", "Eval coverage", "Catalogue"]) {
    assert.match(html, new RegExp(heading));
  }
  assert.match(html, /layout-editorial/);
});

test("the page offers search and carries filter data on every row", () => {
  const html = render(data());
  assert.match(html, /<input[^>]+id="filter-search"/);
  assert.match(html, /<select[^>]+id="filter-type"/);
  assert.match(html, /<select[^>]+id="filter-status"/);
  assert.match(html, /<tr class="asset"[^>]+data-type="skill" data-status="active">/);
  assert.match(html, /id="filter-script"/);
});

test("findings are ranked: problems first, grouped under the rule that fired", () => {
  const html = render(
    data({
      findings: {
        problems: ["skills/a: missing SKILL.md", "skills/a: missing frontmatter"],
        warnings: ["skills/a: description is 1200 chars"],
        notes: [],
        details: [
          { rule: "skills", severity: "warning", message: "skills/a: description is 1200 chars" },
          { rule: "skills", severity: "problem", message: "skills/a: missing SKILL.md" },
          { rule: "skills", severity: "problem", message: "skills/a: missing frontmatter" },
        ],
      },
    }),
  );
  const problem = html.indexOf("missing SKILL.md");
  const warning = html.indexOf("description is 1200 chars");
  assert.ok(problem !== -1 && warning !== -1);
  assert.ok(problem < warning, "a problem outranks a warning");
  assert.match(html, /class="rule">skills ×2</);
  // The finding names skills/a, so it links at that row in the catalogue.
  assert.match(html, /href="#asset-skill-a"/);
});

test("the catalogue row is the anchor a finding links to", () => {
  assert.match(render(data()), /<tr class="asset" id="asset-skill-a"/);
});

test("coverage counts results, tasks, waivers and the unaccounted", () => {
  const html = render(
    data({
      coverage: [
        { type: "skill", name: "a", path: "skills/a", state: "result" },
        { type: "skill", name: "b", path: "skills/b", state: "waiver" },
        { type: "agent", name: "c", path: "agents/c.md", state: "none" },
      ],
    }),
  );
  assert.match(html, /1 with a recorded result, 0 with a task, 1 waived with "evals: none", 1 unaccounted/);
});

test("stale evidence is named with its age, not counted as coverage", () => {
  const html = render(
    data({ evidenceStale: { days: 90, rows: [{ path: "skills/a", last: "2026-01-05" }] } }),
  );
  assert.match(html, /Evidence older than 90 days/);
  assert.match(html, /skills\/a \(last 2026-01-05\)/);
  assert.doesNotMatch(render(data()), /Evidence older than/);
});

test("the context budget names its cost and the pairs a harness cannot tell apart", () => {
  const html = render(
    data({
      budget: {
        tokens: 120,
        assets: 3,
        top: [{ path: "skills/a", tokens: 80 }],
        collisions: [{ a: "skills/a", b: "skills/b", similarity: 0.75 }],
      },
    }),
  );
  assert.match(html, /about 120 tokens/);
  assert.match(html, /skills\/a/);
  assert.match(html, /0\.75/);
});

test("dead weight and harness links appear only when the snapshot carries them", () => {
  const plain = render(data());
  assert.doesNotMatch(plain, /Dead weight/);
  assert.doesNotMatch(plain, /Harness links/);
  const html = render(
    data({
      stale: { days: 90, rows: [{ path: "skills/b", count: 0, last: null }] },
      links: [
        {
          target: "claude",
          present: true,
          linked: 2,
          missing: 1,
          dangling: 0,
          foreign: 0,
          copy: 0,
          orphan: 0,
          drifted: 0,
          expected: 3,
        },
      ],
    }),
  );
  assert.match(html, /Dead weight/);
  assert.match(html, /never/);
  assert.match(html, /Harness links/);
  assert.match(html, /1 missing/);
});

test("a baseline diff is drawn as deltas and the names that moved", () => {
  const html = render(
    data({
      since: {
        assets: 1,
        problems: -2,
        warnings: 0,
        notes: 0,
        evals: 1,
        evalTasks: -1,
        unaccounted: -1,
        newAssets: ["skills/c"],
        removedAssets: [],
        newFindings: ["skills/c: new finding"],
        resolvedFindings: [],
      },
    }),
  );
  assert.match(html, /Since the baseline/);
  assert.match(html, /class="delta">\+1<\/span> assets/);
  assert.match(html, /class="delta is-down">-2<\/span> problems/);
  assert.match(html, /class="delta is-down">\+1<\/span> eval results/);
  assert.match(html, /class="delta is-up">-1<\/span> eval tasks/);
  assert.match(html, /skills\/c/);
  assert.match(html, /New findings \(1\)/);
});

test("findings render even without details and escape severity attributes", () => {
  const html = render(
    data({
      findings: { problems: ["skills/a: broken"], warnings: [], notes: [] },
    }),
  );
  assert.match(html, /skills\/a: broken/);
  assert.doesNotMatch(html, /No problems/);

  const escaped = render(
    data({
      findings: {
        problems: ["bad"],
        warnings: [],
        notes: [],
        details: [{ rule: "x", severity: 'problem" onclick="x', message: "bad" }],
      },
    }),
  );
  assert.doesNotMatch(escaped, /onclick="x"/);
});

test("the page says which machine panels were not scanned", () => {
  assert.match(render(data()), /Not scanned: transcripts \(--usage\) and harness links \(--links\)\./);
  const scanned = render(data({ stale: { days: 90, rows: [] }, links: [] }));
  assert.doesNotMatch(scanned, /Not scanned/);
});

test("the page is announced to assistive tech and prints as a document", () => {
  const html = render(data());
  assert.match(html, /aria-sort="none"/);
  assert.match(html, /role="status" aria-live="polite"/);
  assert.match(html, /@media print/);
});

test("two renders of one snapshot are byte-identical", () => {
  assert.equal(render(data()), render(data()));
});
