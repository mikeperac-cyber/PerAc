// Integration checks: the scripts act on a real directory, not on mocks.
//
// `scripts/lib/tests/` covers the pure reads. The risky part — creating a junction or a
// symlink, falling back to a copy where Windows cannot link, and detecting a copy that
// drifted — only happens when link.mjs and doctor.mjs touch a directory. This suite links
// into a temporary folder and doctors the result; it never touches the real harness.
import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");

function run(...args) {
  return spawnSync(process.execPath, args, { cwd: repo, encoding: "utf8" });
}

function fresh() {
  return fs.mkdtempSync(path.join(os.tmpdir(), "perac-doctor-"));
}

// Remove a link without following it: a recursive delete through a junction would
// remove the repo folder it points at.
function unlinkOnly(target) {
  try {
    fs.unlinkSync(target);
  } catch {
    fs.rmdirSync(target);
  }
}

test("doctor names the missing assets when nothing is linked yet", () => {
  // A harness dir that exists but has no links: the case where the summary read
  // "0 healthy link(s)" and never said which assets were still unlinked.
  const dest = fresh();
  try {
    fs.mkdirSync(path.join(dest, "skills"), { recursive: true });

    const doctor = run("scripts/doctor.mjs", "--dest", dest);
    assert.equal(doctor.status, 0, doctor.stderr);
    assert.match(doctor.stdout, /not linked \(\d+\):/);
    // The destination is shown relative to the harness dir, which is a temp folder here.
    assert.match(doctor.stdout, /- skills\/librarian -> perac-doctor-[^/]+\/skills\/librarian/);
  } finally {
    fs.rmSync(dest, { recursive: true, force: true });
  }
});
