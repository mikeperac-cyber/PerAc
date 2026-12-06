import test from "node:test";
import assert from "node:assert/strict";
import { tokens, tokenSet, jaccard, coverage, parseDuration, estimateTokens } from "../text.mjs";
import { rank } from "../search.mjs";

test("tokens drop stop words and short words, and fold a plural", () => {
  assert.deepEqual(tokens("Use when reviewing the Pull Requests for it"), ["reviewing", "pull", "request"]);
  assert.deepEqual(tokens(""), []);
  assert.deepEqual(tokens(null), []);
  assert.deepEqual(tokens("class pass"), ["class", "pass"], "a double s is not a plural");
});

test("jaccard and coverage measure shared words, and are 0 for an empty side", () => {
  const a = tokenSet("review diff branch");
  const b = tokenSet("review branch merge");
  assert.equal(jaccard(a, b), 2 / 4);
  assert.equal(coverage(tokenSet("review"), b), 1);
  assert.equal(jaccard(new Set(), b), 0);
  assert.equal(coverage(a, new Set()), 0);
});

test("parseDuration reads days, weeks, months and years, and refuses the rest", () => {
  assert.equal(parseDuration("90"), 90);
  assert.equal(parseDuration("2w"), 14);
  assert.equal(parseDuration("6m"), 180);
  assert.equal(parseDuration("1y"), 365);
  for (const bad of ["30x", "", "-3", "abc", "1.5d"]) assert.equal(parseDuration(bad), null, bad);
});

test("estimateTokens is about four characters to a token", () => {
  assert.equal(estimateTokens("abcdefgh"), 2);
  assert.equal(estimateTokens("abcdefghi"), 3);
  assert.equal(estimateTokens(undefined), 0);
});

test("rank prefers a name hit over a description hit and drops non-matches", () => {
  const rows = [
    { path: "skills/release-notes", name: "release-notes", description: "Use when shipping a change." },
    { path: "skills/changelog", name: "changelog", description: "Use when writing release notes for users." },
    { path: "skills/other", name: "other", description: "Use when painting." },
  ];
  const hits = rank("release notes", rows);
  assert.deepEqual(hits.map((hit) => hit.path), ["skills/release-notes", "skills/changelog"]);
  assert.ok(hits[0].score > hits[1].score);
  assert.deepEqual(rank("   ", rows), [], "a query with no content words matches nothing");
  assert.equal(rank("release notes", rows, { limit: 1 }).length, 1);
});
