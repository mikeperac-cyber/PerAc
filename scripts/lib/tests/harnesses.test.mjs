import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { harnessesFor, supports } from "../index.mjs";

const TABLE = [
  "# Index",
  "",
  "| Type  | Name  | Path           | What it's for | Harnesses    |",
  "| ----- | ----- | -------------- | ------------- | ------------ |",
  "| skill | one   | skills/one     | Claude only   | claude       |",
  "| skill | two   | skills/two     | Both          | claude, codex |",
  "| skill | three | skills/three   | Anywhere      | —            |",
  "| skill | four  | skills/four    | Unstated      |              |",
  "",
].join("\n");

const write = () => {
  const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "perac-index-")), "INDEX.md");
  fs.writeFileSync(file, TABLE);
  return file;
};

test("a row's harnesses are a list, or null when it claims none", () => {
  const file = write();
  assert.deepEqual(harnessesFor("skills/one", file), ["claude"]);
  assert.deepEqual(harnessesFor("skills/two", file), ["claude", "codex"]);
  assert.equal(harnessesFor("skills/three", file), null);
  assert.equal(harnessesFor("skills/four", file), null);
});

test("supports() honours the claim, and an uncatalogued asset is for anywhere", () => {
  const file = write();
  assert.equal(supports("claude", "skills/one", file), true);
  assert.equal(supports("codex", "skills/one", file), false);
  assert.equal(supports("codex", "skills/two", file), true);
  assert.equal(supports("codex", "skills/three", file), true);
  assert.equal(supports("cursor", "skills/not-catalogued", file), true);
});
