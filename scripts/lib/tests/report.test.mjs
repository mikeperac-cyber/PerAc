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
  const html = render(data({ catalogue: [], findings: { problems: ["INDEX.md is missing"], warnings: [], notes: [] } }));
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
  assert.match(html, /<tr class="asset" data-type="skill" data-status="active">/);
  assert.match(html, /id="filter-script"/);
});
