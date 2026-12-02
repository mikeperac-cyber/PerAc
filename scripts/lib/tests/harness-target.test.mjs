import test from "node:test";
import assert from "node:assert/strict";
import os from "node:os";
import path from "node:path";
import { TARGETS, names, target, resolveAsset, baseFor, TargetError } from "../harness-target.mjs";

const base = path.join(os.tmpdir(), "perac-harness");

test("both harnesses are registered", () => {
  assert.deepEqual(names, ["claude", "codex"]);
  assert.equal(TARGETS.claude.settings(path.join(base, "claude")), path.join(base, "claude", "settings.json"));
  assert.equal(TARGETS.codex.settings, null);
});

test("skill and agent destinations follow the harness layout", () => {
  assert.deepEqual(resolveAsset("claude", "skill", "librarian", base), {
    target: "claude",
    base,
    dest: path.join(base, "skills", "librarian"),
    dir: true,
  });
  assert.equal(resolveAsset("claude", "agent", "critic", base).dest, path.join(base, "agents", "critic.md"));
  assert.equal(resolveAsset("codex", "skill", "librarian", base).dest, path.join(base, "skills", "librarian"));
});

test("a harness without a place for a type is an error, not a bad path", () => {
  assert.throws(() => resolveAsset("claude", "mcp", "notes", base), TargetError);
});

test("an unknown harness names the ones that exist", () => {
  assert.throws(() => target("cursor"), /unknown harness "cursor" — expected claude or codex/);
});

test("baseFor honours the --dest override", () => {
  assert.equal(baseFor("claude", base), path.resolve(base));
});
