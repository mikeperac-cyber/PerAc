import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { root } from "../workspace.mjs";
import { linkState } from "../link-state.mjs";

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "perac-link-"));
test.after(() => fs.rmSync(tmp, { recursive: true, force: true }));

const make = (name, contents) => {
  const dir = path.join(tmp, name);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, "SKILL.md"), contents);
  return dir;
};

test("missing when nothing is at the link path", () => {
  assert.deepEqual(linkState(path.join(tmp, "nothing"), path.join(tmp, "repo")), { state: "missing" });
});

test("linked for a junction into the repo", () => {
  const link = path.join(tmp, "linked-skill");
  fs.symlinkSync(path.join(root, "skills", "librarian"), link, "junction");
  const state = linkState(link, path.join(root, "skills", "librarian"));
  assert.equal(state.state, "linked");
  assert.equal(state.target, "skills/librarian");
});

test("foreign for a link that leaves the repo", () => {
  const outside = make("outside", "x");
  const link = path.join(tmp, "foreign-skill");
  fs.symlinkSync(outside, link, "junction");
  assert.equal(linkState(link, path.join(root, "skills", "librarian")).state, "foreign");
});

test("dangling for a link whose target is gone", () => {
  const link = path.join(tmp, "dangling-skill");
  fs.symlinkSync(path.join(tmp, "does-not-exist"), link, "junction");
  assert.equal(linkState(link, path.join(tmp, "repo")).state, "dangling");
});

test("copy is identical or drifted, never linked", () => {
  const repo = make("repo-copy", "same");
  const copy = make("copy-identical", "same");
  assert.deepEqual(linkState(copy, repo), { state: "copy", drifted: false });

  fs.writeFileSync(path.join(copy, "SKILL.md"), "different");
  assert.deepEqual(linkState(copy, repo), { state: "copy", drifted: true });
});

test("orphan when the repo has no counterpart", () => {
  const orphan = make("orphan-skill", "x");
  assert.deepEqual(linkState(orphan, path.join(tmp, "repo-missing")), { state: "orphan" });
});
