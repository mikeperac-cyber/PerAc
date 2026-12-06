import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { parse, render, hasPath, missing, appendRow, statusFor, setStatus } from "../index.mjs";

const TABLE = [
  "# Index",
  "",
  "| Type   | Name      | Path                | What it's for                     | Harnesses |",
  "| ------ | --------- | ------------------- | --------------------------------- | --------- |",
  "| skill  | search    | skills/search       | Search things                     | claude    |",
  "| skill  | search-plus | skills/search-plus | Search more, with a \\| pipe     | claude    |",
  "",
].join("\n");

test("parses rows and ignores the header and the separator", () => {
  const rows = parse(TABLE);
  assert.equal(rows.length, 2);
  assert.deepEqual(rows[0], {
    type: "skill",
    name: "search",
    path: "skills/search",
    description: "Search things",
    harnesses: "claude",
    // A row written before the Status column existed is active, not unclassifiable.
    status: "active",
  });
});

test("reads the Status cell, and a row without one is active", () => {
  const text = [
    "| Type | Name | Path | What it's for | Harnesses | Status |",
    "| --- | --- | --- | --- | --- | --- |",
    "| skill | old | skills/old | Use when old. | claude | deprecated |",
  ].join("\n");
  assert.equal(parse(TABLE)[0].status, "active");
  assert.equal(parse(text)[0].status, "deprecated");

  const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "perac-index-")), "INDEX.md");
  fs.writeFileSync(file, text);
  assert.equal(statusFor("skills/old", file), "deprecated");
  assert.equal(statusFor("skills/absent", file), null);
});

test("unescapes a pipe inside a description", () => {
  assert.equal(parse(TABLE)[1].description, "Search more, with a | pipe");
});

test("path membership is exact, not a substring", () => {
  const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "perac-index-")), "INDEX.md");
  fs.writeFileSync(file, TABLE);
  assert.equal(hasPath("skills/search", file), true);
  assert.equal(hasPath("skills/search-plus", file), true);
  assert.equal(hasPath("skills/search-pl", file), false);
  assert.equal(hasPath("skills/sear", file), false);
});

test("missing() reports only uncatalogued paths", () => {
  const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "perac-index-")), "INDEX.md");
  fs.writeFileSync(file, TABLE);
  assert.deepEqual(missing(["skills/search", "skills/new"], file), ["skills/new"]);
});

test("appendRow writes once and skips an existing path", () => {
  const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "perac-index-")), "INDEX.md");
  fs.writeFileSync(file, TABLE);
  assert.equal(appendRow({ type: "agent", name: "critic", path: "agents/critic", description: "Reviews a | diff" }, file), 1);
  assert.equal(appendRow({ type: "agent", name: "critic", path: "agents/critic", description: "dupe" }, file), 0);
  const row = parse(fs.readFileSync(file, "utf8")).find((entry) => entry.path === "agents/critic");
  assert.equal(row.description, "Reviews a | diff");
  assert.equal(row.status, "active");

  appendRow({ type: "agent", name: "trial", path: "agents/trial", description: "Trial", status: "trial" }, file);
  assert.equal(parse(fs.readFileSync(file, "utf8")).find((entry) => entry.path === "agents/trial").status, "trial");
});
test("render re-pads the table and is stable on a second pass", () => {
  const text = [
    "| Type | Name | Path | What it's for | Harnesses | Status |",
    "| --- | --- | --- | --- | --- | --- |",
    "| skill | search | skills/search | Search things | claude | active |",
    "| skill | find | skills/find | Use when finding | claude | active |",
    "",
  ].join("\n");
  const once = render(text, parse(text));
  assert.match(once, /\| skill \| search \| skills\/search \|/);
  assert.equal(render(once, parse(once)), once);
});

test("render keeps a column that an older table did not have", () => {
  const text = [
    "| Type | Name | Path | What it's for | Harnesses |",
    "| --- | --- | --- | --- | --- |",
    "| skill | search | skills/search | Search things | claude |",
    "",
  ].join("\n");
  const rendered = render(text, parse(text));
  assert.match(rendered.split("\n")[0], /Status/);
  assert.equal(parse(rendered)[0].status, "active");
});

test("setStatus changes one row, reports whether anything changed, and rejects a bad status", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-status-"));
  const file = path.join(dir, "INDEX.md");
  try {
    fs.writeFileSync(file, TABLE);
    assert.equal(setStatus("skills/search", "deprecated", file), true);
    assert.equal(statusFor("skills/search", file), "deprecated");
    assert.equal(statusFor("skills/search-plus", file), "active", "the neighbouring row is untouched");
    assert.match(parse(fs.readFileSync(file, "utf8"))[1].description, /with a \| pipe/, "an escaped pipe survives the rewrite");
    assert.equal(setStatus("skills/search", "deprecated", file), false, "already that status");
    assert.equal(setStatus("skills/missing", "active", file), false, "no such row");
    assert.throws(() => setStatus("skills/search", "retired", file), /unknown status/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
