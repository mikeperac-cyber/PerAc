import test from "node:test";
import assert from "node:assert/strict";
import { graph, unexplained } from "../pipeline.mjs";

test("a skill outside the chain must say so", () => {
  assert.equal(unexplained(null, false, false), true, "no next step, named by none, no waiver");
  assert.equal(unexplained(null, false, true), false, "an explicit pipeline: none is a decision");
  assert.equal(unexplained("skills/code-review", false, false), false, "a next step joins the chain");
  assert.equal(unexplained(null, true, false), false, "being named by another skill joins the chain");
});

test("graph() reads the chain as data", () => {
  const result = graph();
  assert.equal(result.end, "skills/release-notes");
  assert.deepEqual(result.stranded, []);
  assert.deepEqual(result.problems, []);
  const problemFrame = result.steps.find((step) => step.skill === "skills/problem-frame");
  assert.equal(problemFrame?.next, "skills/idea-diverge");
  for (const step of result.steps) {
    if (step.skill !== result.end) assert.ok(step.next, `${step.skill} names a next step`);
  }
});
