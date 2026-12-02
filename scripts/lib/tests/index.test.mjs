import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { parse, hasPath, missing, appendRow } from "../index.mjs";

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
  });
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
});
