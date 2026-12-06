import test from "node:test";
import assert from "node:assert/strict";
import { argvFor, runDir, withAssetPrompt } from "../evals-run.mjs";

test("argvFor adds a model and, only for the second run, the asset", () => {
  const baseline = argvFor("claude", { model: "sonnet", prompt: "Review this diff." });
  assert.deepEqual(baseline, ["-p", "Review this diff.", "--model", "sonnet"]);

  const withAsset = argvFor("claude", { model: "sonnet", prompt: "Review this diff.", systemPrompt: "skill text" });
  assert.equal(withAsset.at(-2), "--append-system-prompt");
  assert.equal(withAsset.at(-1), "skill text");
});

test("argvFor refuses a harness it cannot drive", () => {
  assert.equal(argvFor("codex", { model: "o3", prompt: "x" }), null);
});

test("runDir is one directory per task and timestamp, with no colons", () => {
  const dir = runDir("code-review-guard", new Date("2026-02-05T12:30:00Z"));
  assert.match(dir, /evals[\\/]runs[\\/]code-review-guard[\\/]2026-02-05_12-30-00$/);
});

test("withAssetPrompt keeps the task prompt first and names the asset", () => {
  const text = withAssetPrompt("Review this.", "skills/code-review", "# Code review");
  assert.ok(text.startsWith("Review this."));
  assert.match(text, /# Loaded skill: skills\/code-review/);
});
