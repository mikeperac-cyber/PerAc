import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { health } from "../link-health.mjs";
import { root } from "../workspace.mjs";

test("an empty harness root reports every expected link missing", () => {
  const base = fs.mkdtempSync(path.join(os.tmpdir(), "perac-health-"));
  try {
    const rows = health({ bases: { claude: base } });
    const claude = rows.find((row) => row.target === "claude");
    assert.ok(claude, "claude is one of the harnesses");
    assert.equal(claude.present, true, "the fixture folder exists");
    assert.equal(claude.linked, 0);
    assert.equal(claude.missing, claude.expected);
    assert.ok(claude.expected > 0, "the workspace claims some claude links");
    assert.equal(claude.dangling, 0);
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
});

test("a harness that is not there is reported, not guessed", () => {
  const rows = health({ bases: { claude: path.join(os.tmpdir(), "perac-health-missing-root") } });
  const claude = rows.find((row) => row.target === "claude");
  assert.equal(claude.present, false);
  assert.equal(claude.linked, 0);
});

test("an orphaned repo link inside the harness is counted under orphan", () => {
  const base = fs.mkdtempSync(path.join(os.tmpdir(), "perac-health-orphan-"));
  try {
    const skillsDir = path.join(base, "skills");
    fs.mkdirSync(skillsDir, { recursive: true });
    // Unrelated local directory is ignored, while a link into this repo for a removed skill is an orphan.
    fs.mkdirSync(path.join(skillsDir, "third-party-skill"));
    fs.symlinkSync(
      path.join(root, "skills", "removed-skill"),
      path.join(skillsDir, "removed-skill"),
      process.platform === "win32" ? "junction" : "dir",
    );
    const claude = health({ targets: ["claude"], bases: { claude: base } })[0];
    assert.equal(claude.orphan, 1);
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
});
