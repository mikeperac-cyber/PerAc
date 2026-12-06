import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const run = (...args) => spawnSync(process.execPath, args, { cwd: repo, encoding: "utf8" });

function copyOfIndex() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-index-cmd-"));
  const file = path.join(dir, "INDEX.md");
  fs.copyFileSync(path.join(repo, "INDEX.md"), file);
  return file;
}

// Row lines only: the header and separator are layout, not catalogue entries.
const rowCount = (text) => text.split("\n").filter((line) => line.startsWith("| ") && !/^\| (Type|---)/.test(line)).length;

test("index --check names a stale description, --fix rewrites it", () => {
  const file = copyOfIndex();
  const original = fs.readFileSync(file, "utf8");
  const lines = original.split("\n");
  const at = lines.findIndex((line) => line.startsWith("| skill   | librarian"));
  assert.ok(at > 0, "the librarian row should be in INDEX.md");
  lines[at] = lines[at].replace(/Use when[^|]*/, "A description nobody wrote ");
  fs.writeFileSync(file, lines.join("\n"));

  const check = run("scripts/index.mjs", "--file", file, "--check");
  assert.equal(check.status, 1, check.stdout + check.stderr);
  assert.match(check.stdout, /skills\/librarian: description/);

  const fix = run("scripts/index.mjs", "--file", file, "--fix");
  assert.equal(fix.status, 0, fix.stderr);
  const fixed = fs.readFileSync(file, "utf8");
  assert.doesNotMatch(fixed, /A description nobody wrote/);
  assert.equal(rowCount(fixed), rowCount(original));

  const again = run("scripts/index.mjs", "--file", file, "--check");
  assert.equal(again.status, 0, again.stdout);
});

test("index --fix appends a missing row and never drops an unmanaged one", () => {
  const file = copyOfIndex();
  const original = fs.readFileSync(file, "utf8");
  const kept = original.split("\n").filter((line) => !line.startsWith("| skill   | librarian"));
  fs.writeFileSync(file, kept.join("\n"));

  const fix = run("scripts/index.mjs", "--file", file, "--fix");
  assert.equal(fix.status, 0, fix.stderr);
  assert.match(fix.stdout, /\+ skills\/librarian: missing row/);
  const fixed = fs.readFileSync(file, "utf8");
  assert.match(fixed, /\| skills\/librarian /);
  // profiles/build.json is not an asset this command enumerates, so its row stays.
  assert.match(fixed, /\| profiles\/build\.json /);
  assert.equal(rowCount(fixed), rowCount(original));
});
