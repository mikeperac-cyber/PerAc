// The commands themselves: the entry point, the commands the docs tell you to run, and
// the machine-readable output a hook or editor reads.
//
// A stale command in the README is otherwise found only when someone tries it, and
// check.mjs was the one command with no machine-readable form.
import test from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");

function run(...args) {
  return spawnSync(process.execPath, args, { cwd: repo, encoding: "utf8" });
}

test("every command the README shows exists", () => {
  const readme = fs.readFileSync(path.join(repo, "README.md"), "utf8");
  const commands = [...readme.matchAll(/node (scripts\/[a-z-]+\.mjs)/g)].map((match) => match[1]);
  assert.ok(commands.length > 0, "the README should show the commands");
  for (const command of new Set(commands)) {
    assert.ok(fs.existsSync(path.join(repo, command)), `README shows ${command}, which does not exist`);
  }
});

test("bin/perac lists the commands and refuses an unknown one", () => {
  const listed = run("bin/perac", "--list");
  assert.equal(listed.status, 0, listed.stderr);
  for (const script of ["check.mjs", "doctor.mjs", "link.mjs"]) {
    assert.match(listed.stdout, new RegExp(script.replace(".", "\\.")));
  }

  const unknown = run("bin/perac", "nope");
  assert.equal(unknown.status, 1);
  assert.match(unknown.stderr, /unknown command "nope"/);
});

test("bin/perac runs a command with its own flags", () => {
  const result = run("bin/perac", "doctor", "--backups", "--dest", path.join(repo, "does-not-exist"));
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /no backups/);
});

test("perac report writes a self-contained document and creates parent dirs", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-report-"));
  try {
    const out = path.join(dir, "nested", "report.html");
    const result = run("bin/perac", "report", "--out", out);
    assert.equal(result.status, 0, result.stderr);
    assert.match(fs.readFileSync(out, "utf8"), /^<!doctype html>/i);
    assert.match(result.stdout, /report\.html|\.html/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("perac report refuses a layout it does not have", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-report-"));
  try {
    const out = path.join(dir, "report.html");
    const result = run("bin/perac", "report", "--layout", "neon", "--out", out);
    assert.equal(result.status, 1);
    assert.match(result.stderr, /neon/);
    assert.equal(fs.existsSync(out), false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("perac serve answers the document on loopback", async () => {
  const child = spawn(process.execPath, [path.join(repo, "scripts", "serve.mjs"), "--port", "0"], { encoding: "utf8" });
  try {
    const url = await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("no URL printed")), 10_000);
      child.stdout.on("data", (chunk) => {
        const match = String(chunk).match(/http:\/\/127\.0\.0\.1:\d+/);
        if (match) {
          clearTimeout(timer);
          resolve(match[0]);
        }
      });
    });
    const page = await fetch(url);
    assert.equal(page.status, 200);
    assert.match(page.headers.get("content-type"), /text\/html/);
    assert.match(await page.text(), /<!doctype html>/i);
    assert.equal((await fetch(`${url}/nope`)).status, 404);

    // A query string is the page with a filter, not a 404 — the client script reads it.
    const filtered = await fetch(`${url}/?q=review&status=active`);
    assert.equal(filtered.status, 200);
    assert.match(await filtered.text(), /id="filter-search"/);
    assert.equal((await fetch(`${url}/?layout=neon`)).status, 400, "an unknown layout is refused, not ignored");
  } finally {
    child.kill();
  }
});

test("perac report --json is a snapshot a later run can compare against", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-baseline-"));
  try {
    const baseline = path.join(dir, "baseline.json");
    const out = path.join(dir, "report.html");
    const first = run("bin/perac", "report", "--json");
    assert.equal(first.status, 0, first.stderr);
    const parsed = JSON.parse(first.stdout);
    assert.equal(typeof parsed.stats.assets, "number");
    assert.equal(parsed.since, undefined, "a baseline is not itself a diff");
    assert.ok(Array.isArray(parsed.catalogue) && parsed.catalogue.length > 0);
    fs.writeFileSync(baseline, first.stdout);

    const second = run("bin/perac", "report", "--baseline", baseline, "--out", out);
    assert.equal(second.status, 0, second.stderr);
    const html = fs.readFileSync(out, "utf8");
    assert.match(html, /Since the baseline/);
    assert.match(html, />0<\/span> assets/, "an unchanged run reports no movement");
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("a report never carries a machine-specific absolute path", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-path-"));
  try {
    const out = path.join(dir, "report.html");
    assert.equal(run("bin/perac", "report", "--out", out).status, 0);
    const html = fs.readFileSync(out, "utf8");
    assert.doesNotMatch(html, /[A-Za-z]:[\\/]Users[\\/]/);
    assert.doesNotMatch(html, /\/(?:Users|home)\/[A-Za-z0-9._-]{2,}\//);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("check --json reports the same verdict as a machine-readable object", () => {
  const result = run("scripts/check.mjs", "--json");
  const report = JSON.parse(result.stdout);
  assert.equal(typeof report.ok, "boolean");
  assert.ok(Array.isArray(report.problems));
  assert.equal(report.ok, report.problems.length === 0);
  assert.equal(result.status, report.ok ? 0 : 1);
});

test("a bad value is refused before the command does any work", () => {
  const days = run("scripts/usage.mjs", "--days", "abc");
  assert.equal(days.status, 2, "a non-numeric --days must not silently scan everything");
  assert.match(days.stderr, /--days "abc"/);

  const target = run("scripts/init.mjs", "--target", "bogus");
  assert.equal(target.status, 2);
  assert.match(target.stderr, /unknown target "bogus"/);
  assert.equal(target.stdout, "", "nothing is announced for a target that does not exist");

  const badCmd = run("scripts/evals.mjs", "bogus");
  assert.equal(badCmd.status, 2);
  assert.match(badCmd.stderr, /unknown command "bogus"/);

  const missingTask = run("scripts/evals.mjs", "record");
  assert.equal(missingTask.status, 1);
  assert.match(missingTask.stderr, /name a task/);

  const badEvalTimeout = run("scripts/evals.mjs", "run", "code-review-guard", "--model", "x", "--timeout", "-5");
  assert.equal(badEvalTimeout.status, 2);
  assert.match(badEvalTimeout.stderr, /--timeout/);

  const badRouteTimeout = run("scripts/route.mjs", "--timeout", "abc");
  assert.equal(badRouteTimeout.status, 2);
  assert.match(badRouteTimeout.stderr, /--timeout/);
});

test("evals run leaves no run directory for a harness it cannot drive", () => {
  const runs = path.join(repo, "evals", "runs", "code-review-guard");
  const count = () => (fs.existsSync(runs) ? fs.readdirSync(runs).length : 0);
  const before = count();
  const result = run("scripts/evals.mjs", "run", "code-review-guard", "--harness", "codex", "--model", "x");
  assert.equal(result.status, 2);
  assert.match(result.stderr, /codex is not wired yet/);
  assert.equal(count(), before, "a refused run must not write evals/runs/");
});
