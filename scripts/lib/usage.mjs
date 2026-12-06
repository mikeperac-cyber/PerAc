// The transcript walk, as data: which assets the harness logs mention.
//
// `usage.mjs` and `report --usage` both read the logs through here, so the page's
// "last mentioned" column and the command's counts cannot disagree.
//
// The walk reads the home directory (`~/.claude/projects`, `~/.codex/sessions`), so it
// is the slow, optional part of the report: `snapshot()` only calls it when asked.

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { names } from "./catalog.mjs";

// Both harnesses write JSONL transcripts; only Claude's were read before, so a Codex
// session looked like "asset never used".
export const SOURCES = {
  claude: {
    label: "claude",
    dir: path.join(os.homedir(), ".claude", "projects"),
  },
  codex: {
    label: "codex",
    dir: path.join(os.homedir(), ".codex", "sessions"),
  },
};

export const sources = Object.keys(SOURCES);

// A line holds nothing but whitespace rarely, and `line.trim()` built a copy of every
// line to find out. Testing the first byte answers it for any line that starts with
// content, which is all but a handful of them.
const blank = (buffer, from, to) => {
  if (from >= to) return true;
  if (buffer[from] > 32) return false;
  for (let i = from + 1; i < to; i += 1) if (buffer[i] > 32) return false;
  return true;
};

// `lines` is reported and nothing else reads it, so it is counted over bytes instead of
// by decoding each file and splitting it into an array of strings.
const countLines = (buffer) => {
  let count = 0;
  let start = 0;
  for (;;) {
    const end = buffer.indexOf(10, start);
    const stop = end === -1 ? buffer.length : end;
    if (stop > start && !blank(buffer, start, stop)) count += 1;
    if (end === -1) return count;
    start = end + 1;
  }
};

// A mention only counts when it sits in a recorded tool call. Matching the fields
// anywhere in the line counted a pasted example or a settings file as a use; the
// structural check is what makes a count attributable to the harness rather than to text
// that happens to look like it.
const CALLS = ["tool_use", "function_call"];

function callsIn(node, found = []) {
  if (!node || typeof node !== "object") return found;
  if (Array.isArray(node)) {
    for (const child of node) callsIn(child, found);
    return found;
  }
  if (CALLS.includes(node.type)) found.push(node);
  for (const value of Object.values(node)) callsIn(value, found);
  return found;
}

// Codex records the call's arguments as a JSON string; Claude as an object.
function parseArguments(value) {
  if (value && typeof value === "object") return value;
  if (typeof value !== "string") return null;
  try {
    return JSON.parse(value);
  } catch {
    return null;
  }
}

function refsIn(record) {
  const refs = [];
  for (const call of callsIn(record)) {
    const input = parseArguments(call.input) ?? parseArguments(call.arguments) ?? {};
    if (typeof input.skill === "string") refs.push({ type: "skill", name: input.skill });
    if (typeof input.subagent_type === "string") refs.push({ type: "agent", name: input.subagent_type });
  }
  return refs;
}

// The timestamp and the tool calls of the line holding an offset. Parsed once per line,
// and only for lines that mention an asset.
const readLine = (buffer, start) => {
  const end = buffer.indexOf(10, start + 1);
  const text = buffer.subarray(start + 1, end === -1 ? buffer.length : end).toString("utf8");
  try {
    const parsed = JSON.parse(text);
    return { time: Date.parse(parsed.timestamp ?? parsed.created_at ?? "") || 0, refs: refsIn(parsed) };
  } catch {
    return { time: 0, refs: [] };
  }
};

/** Every transcript (`*.jsonl`) under the chosen harness directories. */
export function transcriptFiles({ source = "all", roots = null } = {}) {
  const files = [];
  const walk = (dir) => {
    if (!fs.existsSync(dir)) return;
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith(".jsonl")) files.push(full);
    }
  };
  for (const definition of Object.values(SOURCES)) {
    if (source !== "all" && source !== definition.label) continue;
    walk(roots?.[definition.label] ?? definition.dir);
  }
  return files;
}

/**
 * scan({ days = 0, source = "all", roots = null } = {}) → { files, lines, rows }
 *
 * `files` and `lines` are what was read, `rows` is one entry per mentioned asset:
 * { type, name, count, first, last } with `first`/`last` epoch milliseconds (0 when
 * the log line carries no timestamp), sorted by hits and then by name.
 *
 * `roots` overrides a harness directory (`{ claude: "/tmp/fixture" }`) so a test can
 * scan logs whose mentions are known instead of whatever this machine happens to have.
 */
export function scan({ days = 0, source = "all", roots = null } = {}) {
  const cutoff = days > 0 ? Date.now() - days * 86_400_000 : 0;

  const files = transcriptFiles({ source, roots });

  const stats = new Map();
  const bump = (type, name, time) => {
    const key = `${type}:${name}`;
    const current = stats.get(key) ?? { type, name, count: 0, first: 0, last: 0 };
    current.count += 1;
    // A line without a timestamp says nothing about when the asset was used, so it must
    // not drag `first` back to 0 and flatten the window the row exists to show.
    if (time) {
      current.first = current.first === 0 ? time : Math.min(current.first, time);
      current.last = Math.max(current.last, time);
    }
    stats.set(key, current);
  };

  // Which asset a name belongs to. A name that is not in here is somebody else's skill,
  // so it is not a hit — this is what keeps `code-reviewer` from counting as `code-review`.
  const kind = new Map();
  for (const name of names("skill")) kind.set(name, "skill");
  for (const name of names("agent")) kind.set(name, "agent");

  // What each literal records. `subagent_type` names an agent, so a skill name appearing
  // there is a delegation to somebody else, not a load of that skill.
  const loads = new Map([
    ['"skill"', "skill"],
    ["subagent_type", "agent"],
    ["Skill(", "skill"],
  ]);

  // The three ways a transcript records a mention, each anchored on the literal that
  // introduces it. Matching the buffer against a literal and reading a short window of
  // it is what replaced a regex pass over every line: 232k lines, 28 patterns, 16 seconds.
  const forms = [
    { needle: '"skill"', pattern: /^"skill"\s*:\s*"([a-z0-9-]+)"/ },
    { needle: "subagent_type", pattern: /^subagent_type"\s*:\s*"([a-z0-9-]+)"/ },
    { needle: "Skill(", pattern: /^Skill\(\s*([a-z0-9-]+)/ },
  ].map((form) => ({ ...form, mark: Buffer.from(form.needle, "utf8") }));

  let lines = 0;
  for (const file of files) {
    if (cutoff > 0) {
      try {
        if (fs.statSync(file).mtimeMs < cutoff) continue;
      } catch {
        continue;
      }
    }
    // Bytes, not a decoded string: the corpus here is over a gigabyte, the mentions are
    // ASCII, and a search of the buffer never decodes the files that mention nothing.
    const buffer = fs.readFileSync(file);
    lines += countLines(buffer);

    const parsed = new Map();
    for (const form of forms) {
      let at = buffer.indexOf(form.mark);
      while (at !== -1) {
        // A name is short, so 96 bytes of context are enough to read it and decide.
        const window = buffer.subarray(at, Math.min(at + 96, buffer.length)).toString("latin1");
        const match = form.pattern.exec(window);
        if (match) {
          const type = kind.get(match[1]);
          if (type === loads.get(form.needle)) {
            const start = buffer.lastIndexOf(10, at);
            let line = parsed.get(start);
            if (!line) {
              line = readLine(buffer, start);
              parsed.set(start, line);
            }
            // `Skill(name)` is how an older transcript rendered the call in text; it
            // carries no record to check, so the literal itself is the evidence.
            const recorded = line.refs.some((ref) => ref.type === type && ref.name === match[1]);
            if (recorded || form.needle === "Skill(") bump(type, match[1], line.time);
          }
        }
        at = buffer.indexOf(form.mark, at + 1);
      }
    }
  }

  const rows = [...stats.values()].sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
  return { files: files.length, lines, rows };
}
