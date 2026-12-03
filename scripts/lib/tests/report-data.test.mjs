import test from "node:test";
import assert from "node:assert/strict";
import { snapshot } from "../report-data.mjs";
import * as index from "../index.mjs";
import * as evidence from "../evidence.mjs";
import { findings } from "../checks.mjs";

test("snapshot() draws on the same data the commands print", () => {
  const data = snapshot();
  const report = findings();
  assert.equal(data.stats.assets, report.assets);
  assert.equal(data.stats.problems, report.problems.length);
  assert.equal(data.catalogue.length, index.rows().length);
  assert.equal(data.evals.length, evidence.results().length);
  for (const row of data.catalogue) {
    assert.ok(row.type && row.name && row.path, "a catalogue row names its asset");
    assert.ok(index.STATUSES.includes(row.status), `known status for ${row.path}`);
    assert.equal(row.lastMentioned, null, "no transcript scan unless asked");
  }
  assert.equal(data.pipeline.end, "skills/review-triage");
});
