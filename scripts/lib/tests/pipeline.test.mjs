import test from "node:test";
import assert from "node:assert/strict";
import { graph } from "../pipeline.mjs";

test("graph() reads the chain as data", () => {
  const result = graph();
  assert.equal(result.end, "skills/review-triage");
  assert.deepEqual(result.stranded, []);
  assert.deepEqual(result.problems, []);
  const problemFrame = result.steps.find((step) => step.skill === "skills/problem-frame");
  assert.equal(problemFrame?.next, "skills/idea-diverge");
  for (const step of result.steps) {
    if (step.skill !== result.end) assert.ok(step.next, `${step.skill} names a next step`);
  }
});
