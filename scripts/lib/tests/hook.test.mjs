import test from "node:test";
import assert from "node:assert/strict";
import { plan } from "../hook.mjs";

test("enables the hook when nothing is configured", () => {
  const result = plan({ hasHook: true, inGit: true, hooksPath: "" });
  assert.equal(result.action, "enable");
  assert.equal(result.line, "core.hooksPath hooks");
});

test("recognises a hook that is already enabled", () => {
  const result = plan({ hasHook: true, inGit: true, hooksPath: "hooks" });
  assert.equal(result.action, "done");
});

test("never overwrites another hooks directory", () => {
  const result = plan({ hasHook: true, inGit: true, hooksPath: ".githooks" });
  assert.equal(result.action, "keep");
  assert.match(result.line, /"\.githooks"/);
});

test("skips when there is no hook file, or no repository to enable it in", () => {
  assert.equal(plan({ hasHook: false, inGit: true, hooksPath: "" }).action, "skip");
  assert.equal(plan({ hasHook: true, inGit: false, hooksPath: "" }).action, "skip");
});
