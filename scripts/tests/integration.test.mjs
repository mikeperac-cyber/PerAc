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

test("doctor --backups shows a literal suffix when the name has no timestamp", () => {
  const dest = fresh();
  try {
    // An older version of the tools left .bak-doctor; a current one leaves a
    // timestamped .bak-<ISO>. Both must be reported, and differently.
    fs.writeFileSync(path.join(dest, "settings.json.bak-doctor"), "{}\n");
    fs.writeFileSync(path.join(dest, "config.json.bak-2026-12-03T13-31-46"), "{}\n");

    const doctor = run("scripts/doctor.mjs", "--dest", dest, "--backups");
    assert.equal(doctor.status, 0, doctor.stderr);
    assert.match(doctor.stdout, /suffix "doctor"/);
    assert.match(doctor.stdout, /2026-12-03 13-31-46/);
    assert.doesNotMatch(doctor.stdout, /unknown date/);
  } finally {
    fs.rmSync(dest, { recursive: true, force: true });
  }
});

test("link --apply into a temporary harness, then doctor passes", () => {
  const dest = fresh();
  try {
    const linked = run("scripts/link.mjs", "--dest", dest, "--apply");
    assert.equal(linked.status, 0, linked.stderr);
    assert.ok(fs.existsSync(path.join(dest, "skills", "librarian")));

    const doctor = run("scripts/doctor.mjs", "--dest", dest);
    assert.equal(doctor.status, 0, doctor.stderr);
    assert.match(doctor.stdout, /healthy link/);
  } finally {
    fs.rmSync(dest, { recursive: true, force: true });
  }
});

test("doctor fails on a copy that drifted from the repo", () => {
  const dest = fresh();
  try {
    const linked = run("scripts/link.mjs", "--dest", dest, "--apply");
    assert.equal(linked.status, 0, linked.stderr);

    const copy = path.join(dest, "skills", "librarian");
    unlinkOnly(copy);
    fs.cpSync(path.join(repo, "skills", "librarian"), copy, { recursive: true });
    fs.appendFileSync(path.join(copy, "SKILL.md"), "\nlocal edit\n");

    const doctor = run("scripts/doctor.mjs", "--dest", dest);
    assert.equal(doctor.status, 1);
    assert.match(doctor.stderr, /drifted/);
  } finally {
    fs.rmSync(dest, { recursive: true, force: true });
  }
});

test("a profile links only what it lists", () => {
  const dest = fresh();
  try {
    const linked = run("scripts/link.mjs", "--profile", "web", "--dest", dest, "--apply");
    assert.equal(linked.status, 0, linked.stderr);
    assert.deepEqual([...fs.readdirSync(path.join(dest, "skills"))].sort(), [
      "code-review",
      "implementation-plan",
      "librarian",
      "release-notes",
      "ui-design",
    ]);
  } finally {
    fs.rmSync(dest, { recursive: true, force: true });
  }
});

test("doctor --backups reports an empty target and exits clean", () => {
  const dest = fresh();
  try {
    const doctor = run("scripts/doctor.mjs", "--dest", dest, "--backups");
    assert.equal(doctor.status, 0, doctor.stderr);
    assert.match(doctor.stdout, /no backups/);
  } finally {
    fs.rmSync(dest, { recursive: true, force: true });
  }
});

test("doctor --fix replaces an identical copy with a link", () => {
  const dest = fresh();
  try {
    const linked = run("scripts/link.mjs", "--dest", dest, "--apply");
    assert.equal(linked.status, 0, linked.stderr);

    // Replace the link with a real copy: the state doctor calls "identical, will drift".
    const linkPath = path.join(dest, "skills", "librarian");
    unlinkOnly(linkPath);
    fs.cpSync(path.join(repo, "skills", "librarian"), linkPath, { recursive: true });

    const dry = run("scripts/doctor.mjs", "--dest", dest, "--fix");
    assert.equal(dry.status, 0, dry.stderr);
    assert.match(dry.stdout, /1 repair\(s\) possible/);
    assert.equal(fs.lstatSync(linkPath).isSymbolicLink(), false, "a dry run must not repair");

    const fixed = run("scripts/doctor.mjs", "--dest", dest, "--fix", "--apply");
    assert.equal(fixed.status, 0, fixed.stderr);
    assert.ok(fs.lstatSync(linkPath).isSymbolicLink());
    assert.match(fixed.stdout, /copy kept as .*\.bak-/);

    const after = run("scripts/doctor.mjs", "--dest", dest);
    assert.equal(after.status, 0, after.stderr);
    assert.doesNotMatch(after.stderr, /will drift/);
  } finally {
    fs.rmSync(dest, { recursive: true, force: true });
  }
});

test("registering without --apply writes no config", () => {
  const dir = fresh();
  try {
    const file = path.join(dir, "config.json");
    const result = run("scripts/mcp-test.mjs", "--register", "--dest", file);
    // A server nobody has built yet (a fresh clone, CI) fails its handshake. That is build
    // state, not what this test is about, so it may fail only for that reason.
    const output = `${result.stdout}${result.stderr}`;
    assert.ok(result.status === 0 || /not built/.test(output), output);
    assert.equal(fs.existsSync(file), false, "a dry run writes nothing, built or not");
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
