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

/**
 * scan({ days = 0, source = "all" } = {}) → { files, lines, rows }
 *
 * `files` and `lines` are what was read, `rows` is one entry per mentioned asset:
 * { type, name, count, first, last } with `first`/`last` epoch milliseconds (0 when
 * the log line carries no timestamp), sorted by hits and then by name.
 */
export function scan({ days = 0, source = "all" } = {}) {
  const cutoff = days > 0 ? Date.now() - days * 86_400_000 : 0;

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
    walk(definition.dir);
  }

  const stats = new Map();
  const bump = (type, name, time) => {
    const key = `${type}:${name}`;
    const current = stats.get(key) ?? { type, name, count: 0, first: 0, last: 0 };
    current.count += 1;
    current.first = current.first === 0 ? time : Math.min(current.first, time);
    current.last = Math.max(current.last, time);
    stats.set(key, current);
  };

  const patternsFor = (type, name) => [
    // Delegation records the agent type explicitly.
    type === "agent" ? new RegExp(`"subagent_type"\\s*:\\s*"${name}"`, "g") : null,
    // Skill loads are recorded either as a field or as a Skill(...) call.
    type === "skill" ? new RegExp(`"skill"\\s*:\\s*"${name}"`, "g") : null,
    type === "skill" ? new RegExp(`Skill\\(\\s*${name}\\b`, "g") : null,
  ].filter(Boolean);

  const targets = [
    ...names("skill").map((name) => ["skill", name]),
    ...names("agent").map((name) => ["agent", name]),
  ];

  let lines = 0;
  for (const file of files) {
    if (cutoff > 0) {
      try {
        if (fs.statSync(file).mtimeMs < cutoff) continue;
      } catch {
        continue;
      }
    }
    for (const line of fs.readFileSync(file, "utf8").split("\n")) {
      if (!line.trim()) continue;
      lines += 1;
      let time = 0;
      try {
        const parsed = JSON.parse(line);
        time = Date.parse(parsed.timestamp ?? parsed.created_at ?? "") || 0;
      } catch {
        time = 0;
      }
      for (const [type, name] of targets) {
        for (const pattern of patternsFor(type, name)) {
          pattern.lastIndex = 0;
          while (pattern.exec(line) !== null) bump(type, name, time);
        }
      }
    }
  }

  const rows = [...stats.values()].sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
  return { files: files.length, lines, rows };
}
