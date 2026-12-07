import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { scan } from "../usage.mjs";

// A fixture, not this machine's logs: the question is what the scan counts, and real
// transcripts cannot assert that without being read by hand.
const fixture = () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-usage-"));
  fs.writeFileSync(
    path.join(dir, "session.jsonl"),
    [
      '{"timestamp":"2026-01-01T00:00:00Z","type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"release-notes"}}]}}',
      '{"timestamp":"2026-02-01T00:00:00Z","type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"release-notes"}}]}}',
      "Skill(release-notes)",
      '{"timestamp":"2026-02-02T00:00:00Z","type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"someone-elses-skill"}}]}}',
      "Skill(code-reviewer)",
      '{"timestamp":"2026-02-03T00:00:00Z","type":"assistant","message":{"content":[{"type":"tool_use","name":"Task","input":{"subagent_type":"code-review"}}]}}',
      "",
    ].join("\n"),
  );
  fs.writeFileSync(path.join(dir, "notes.txt"), '{"skill":"release-notes"}');
  fs.mkdirSync(path.join(dir, "nested"));
  fs.writeFileSync(
    path.join(dir, "nested", "deep.jsonl"),
    '{"timestamp":"2026-03-01T00:00:00Z","type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"simplify"}}]}}',
  );
  return dir;
};

test("scan() counts a fixture of known tool calls", () => {
  const dir = fixture();
  const result = scan({ source: "claude", roots: { claude: dir } });
  assert.equal(result.files, 2); // .jsonl only: notes.txt is not a transcript
  assert.equal(result.lines, 7); // blank lines are not counted

  const byName = new Map(result.rows.map((row) => [row.name, row]));
  assert.deepEqual([...byName.keys()].sort(), ["release-notes", "simplify"]);

  const notes = byName.get("release-notes");
  assert.equal(notes.count, 3); // two Skill calls and one Skill(...) line
  assert.equal(notes.type, "skill");
  assert.equal(new Date(notes.first).toISOString(), "2026-01-01T00:00:00.000Z");
  // The Skill(...) line carries no timestamp; it must not drag the window to epoch 0.
  assert.equal(new Date(notes.last).toISOString(), "2026-02-01T00:00:00.000Z");

  // `code-review` is a prefix of `code-reviewer`, and a skill name in a delegation
  // record is not a load: neither may count.
  assert.equal(byName.has("code-review"), false);

  // Sorted by hits, so the most used asset is first.
  assert.equal(result.rows[0].name, "release-notes");
  fs.rmSync(dir, { recursive: true, force: true });
});

test("scan() ignores a mention that is not a recorded call", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-usage-"));
  fs.writeFileSync(
    path.join(dir, "session.jsonl"),
    [
      '{"timestamp":"2026-03-01T00:00:00Z","skill":"release-notes"}',
      '{"timestamp":"2026-03-02T00:00:00Z","type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"simplify"}}]}}',
      '',
    ].join("\n"),
  );
  const result = scan({ source: "claude", roots: { claude: dir } });
  assert.deepEqual(result.rows.map((row) => row.name), ["simplify"]);
  fs.rmSync(dir, { recursive: true, force: true });
});

test("scan() honours the day cutoff", () => {
  const dir = fixture();
  const old = new Date("2020-01-01T00:00:00Z");
  fs.utimesSync(path.join(dir, "session.jsonl"), old, old);
  const recent = new Date().toISOString();
  fs.writeFileSync(
    path.join(dir, "nested", "deep.jsonl"),
    [
      '{"timestamp":"2020-03-01T00:00:00Z","type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"release-notes"}}]}}',
      `{"timestamp":"${recent}","type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"simplify"}}]}}`,
      "",
    ].join("\n"),
  );
  const result = scan({ days: 1, source: "claude", roots: { claude: dir } });
  assert.deepEqual(result.rows.map((row) => row.name), ["simplify"]);
  fs.rmSync(dir, { recursive: true, force: true });
});

test("scan() parses Codex backslash-escaped function_call arguments", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perac-usage-codex-"));
  try {
    fs.writeFileSync(
      path.join(dir, "codex.jsonl"),
      [
        '{"timestamp":"2026-04-01T00:00:00Z","type":"function_call","name":"Skill","arguments":"{\\"skill\\":\\"simplify\\"}"}',
        '{"timestamp":"2026-04-02T00:00:00Z","type":"function_call","name":"Task","arguments":"{\\"subagent_type\\":\\"asset-auditor\\"}"}',
        "",
      ].join("\n"),
    );
    const result = scan({ source: "codex", roots: { codex: dir } });
    assert.deepEqual(
      result.rows.map((row) => `${row.type}:${row.name}`).sort(),
      ["agent:asset-auditor", "skill:simplify"],
    );
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
