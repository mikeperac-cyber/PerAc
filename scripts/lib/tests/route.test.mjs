import test from "node:test";
import assert from "node:assert/strict";
import { parseCases, parseAnswers, score, confusions, lexicalRoute, buildPrompt, load } from "../route.mjs";

const rows = [
  { path: "skills/release-notes", name: "release-notes", description: "Use when shipping a change that needs release notes." },
  { path: "skills/simplify", name: "simplify", description: "Use when code is harder to change than it should be." },
];

test("parseCases reads `- prompt -> asset` lines and reports the ones that are not cases", () => {
  const { cases, bad } = parseCases(
    ["# title", "prose", "- write the changelog -> skills/release-notes", "- missing arrow skills/simplify", "- a -> agents/asset-auditor"].join("\n"),
  );
  assert.deepEqual(cases, [
    { prompt: "write the changelog", expected: "skills/release-notes" },
    { prompt: "a", expected: "agents/asset-auditor" },
  ]);
  assert.equal(bad.length, 1);
  assert.equal(bad[0].line, 4);
});

test("the shipped cases all point at assets that exist", () => {
  const { cases, problems } = load();
  assert.deepEqual(problems, []);
  assert.ok(cases.length > 0);
});

test("the lexical router picks the best row, or nothing", () => {
  assert.equal(lexicalRoute("draft the release notes", rows), "skills/release-notes");
  assert.equal(lexicalRoute("paint the fence", rows), null);
});

test("parseAnswers aligns numbered lines to cases and ignores unknown assets", () => {
  const paths = rows.map((row) => row.path);
  const answers = parseAnswers("1: skills/simplify\n2. `skills/release-notes`\n3: none\n9: skills/simplify\n4: skills/invented", 4, paths);
  assert.deepEqual(answers, ["skills/simplify", "skills/release-notes", "none", null]);
});

test("score counts only exact matches, and confusions name the wrong pair", () => {
  const cases = [
    { prompt: "a", expected: "skills/simplify" },
    { prompt: "b", expected: "skills/simplify" },
    { prompt: "c", expected: "skills/release-notes" },
  ];
  const scored = score(cases, ["skills/simplify", "skills/release-notes", null]);
  assert.equal(scored.right, 1);
  assert.equal(scored.total, 3);
  assert.equal(scored.accuracy, 1 / 3);
  assert.deepEqual(confusions(scored.results), [{ pair: "skills/simplify -> skills/release-notes", count: 1 }]);
  assert.equal(score([], []).accuracy, 0);
});

test("buildPrompt lists every asset and numbers every request", () => {
  const prompt = buildPrompt(rows, [{ prompt: "one" }, { prompt: "two" }]);
  assert.match(prompt, /- skills\/simplify: Use when code/);
  assert.match(prompt, /^1\. one$/m);
  assert.match(prompt, /^2\. two$/m);
});
