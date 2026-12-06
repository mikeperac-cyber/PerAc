import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { order, scaffold, status, next, flows, SLUG } from "../flow.mjs";

const withDir = (run) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-flow-"));
  try {
    return run(dir);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
};

test("order follows the pipeline from its head to its end", () => {
  const chain = order();
  assert.equal(chain[0], "problem-frame");
  assert.equal(chain.at(-1), "release-notes");
  assert.equal(new Set(chain).size, chain.length, "no skill appears twice");
});

test("scaffold writes a brief and one file per step, each reading the one before", () => {
  withDir((dir) => {
    const files = scaffold(dir, "demo", ["alpha", "beta"]);
    assert.deepEqual(files, ["00-brief.md", "01-alpha.md", "02-beta.md"]);
    assert.match(fs.readFileSync(path.join(dir, "demo", "01-alpha.md"), "utf8"), /^- input: 00-brief\.md$/m);
    assert.match(fs.readFileSync(path.join(dir, "demo", "02-beta.md"), "utf8"), /^- input: 01-alpha\.md$/m);
    assert.throws(() => scaffold(dir, "demo", ["alpha"]), /already exists/);
    assert.deepEqual(flows(dir), ["demo"]);
  });
});

test("status reads declared state, counts output, and flags a state that disagrees", () => {
  withDir((dir) => {
    scaffold(dir, "demo", ["alpha", "beta", "gamma"]);
    const edit = (file, change) => {
      const full = path.join(dir, "demo", file);
      fs.writeFileSync(full, change(fs.readFileSync(full, "utf8")));
    };
    edit("01-alpha.md", (text) => `${text.replace("status: todo", "status: done")}the problem is X\n`);
    edit("02-beta.md", (text) => text.replace("status: todo", "status: done"));
    edit("03-gamma.md", (text) => `${text}some notes already\n`);

    const steps = status(dir, "demo");
    assert.deepEqual(steps.map((step) => step.state), ["done", "done", "todo"]);
    assert.equal(steps[0].problem, null);
    assert.match(steps[1].problem, /done with nothing under Output/);
    assert.match(steps[2].problem, /output but is still marked todo/);
    assert.equal(next(steps).file, "02-beta.md", "a bare 'done' with no output is not finished");
    assert.equal(next(steps.map((step) => ({ ...step, complete: true }))), null);
  });
});

test("status of a flow that does not exist is an error, and slugs are strict", () => {
  withDir((dir) => assert.throws(() => status(dir, "nope"), /no flow/));
  assert.ok(SLUG.test("login-rework"));
  for (const bad of ["Login", "../x", "a b", ""]) assert.equal(SLUG.test(bad), false, bad);
});
