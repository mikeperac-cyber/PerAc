import test from "node:test";
import assert from "node:assert/strict";
import { parseLog, commits, refExists, resolveAsset, allAssets } from "../changelog.mjs";
import { names } from "../catalog.mjs";

const US = "\u001f";

test("parseLog splits git's unit-separated fields and skips blank lines", () => {
  assert.deepEqual(parseLog(`abc123${US}2026-12-06${US}feat: add a thing\n\n  \nfed456${US}2026-12-05${US}fix: a | pipe\n`), [
    { hash: "abc123", date: "2026-12-06", subject: "feat: add a thing" },
    { hash: "fed456", date: "2026-12-05", subject: "fix: a | pipe" },
  ]);
  assert.deepEqual(parseLog(""), []);
});

test("resolveAsset accepts a name or a path and rejects what is not an asset", () => {
  assert.equal(resolveAsset("code-review"), "skills/code-review");
  assert.equal(resolveAsset("skills/code-review"), "skills/code-review");
  assert.equal(resolveAsset("skills\\code-review\\"), "skills/code-review");
  // Whichever agents exist: the test must not depend on one particular agent being present.
  for (const agent of names("agent")) {
    assert.equal(resolveAsset(`agents/${agent}`), `agents/${agent}.md`);
    assert.equal(resolveAsset(`${agent}.md`), `agents/${agent}.md`);
  }
  assert.equal(resolveAsset("../etc/passwd"), null);
  assert.equal(resolveAsset("nope"), null);
});

test("allAssets lists every skill and agent path", () => {
  const all = allAssets();
  assert.ok(all.includes("skills/code-review"));
  assert.equal(all.length, names("skill").length + names("agent").length);
  for (const agent of names("agent")) assert.ok(all.includes(`agents/${agent}.md`), agent);
});

test("commits reads real history, honours the limit, and refExists tells a typo from a ref", () => {
  assert.equal(refExists("HEAD"), true);
  assert.equal(refExists("definitely-not-a-ref"), false);
  const log = commits("skills/code-review", { limit: 1 });
  assert.ok(log.length <= 1);
  for (const entry of log) assert.match(entry.hash, /^[0-9a-f]{7,}$/);
});
