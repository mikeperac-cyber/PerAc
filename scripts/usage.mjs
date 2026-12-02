#!/usr/bin/env node
// Report which skills and agents actually get used, from Claude Code session logs.
// Heuristic: it matches delegation and skill markers, not a semantic analysis.
//
//   node scripts/usage.mjs
//   node scripts/usage.mjs --days 30
//   node scripts/usage.mjs --json
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { names } from "./lib/catalog.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/usage.mjs",
  summary: "Report which skills and agents the session logs mention (heuristic).",
  flags: ["json"],
  options: { days: { label: "<n>", default: "0" } },
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const days = Number(args.options.days);
const cutoff = days > 0 ? Date.now() - days * 86_400_000 : 0;

const projectDir = path.join(os.homedir(), ".claude", "projects");
const files = [];

function walk(dir) {
  if (!fs.existsSync(dir)) return;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full);
    else if (entry.name.endsWith(".jsonl")) files.push(full);
  }
}
walk(projectDir);

if (files.length === 0) {
  console.log(`no transcripts found under ${projectDir}`);
  process.exit(0);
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
const date = (time) => (time ? new Date(time).toISOString().slice(0, 10) : "—");

if (args.flags.json) {
  console.log(JSON.stringify({ scannedFiles: files.length, scannedLines: lines, usage: rows }, null, 2));
  process.exit(0);
}

console.log(
  `scanned ${files.length} transcript file(s), ${lines} line(s)${days ? ` from the last ${days} day(s)` : ""}\n`,
);
if (rows.length === 0) {
  console.log("no skill or agent mentions found (heuristic)");
} else {
  console.log("type   name".padEnd(46), "hits".padStart(5), "  first       last");
  for (const row of rows) {
    console.log(
      `${row.type.padEnd(7)}${row.name}`.padEnd(46),
      String(row.count).padStart(5),
      `  ${date(row.first)}  ${date(row.last)}`,
    );
  }
}

const unused = targets.filter(([type, name]) => !stats.has(`${type}:${name}`));
if (unused.length) {
  console.log(`\nnever mentioned (${unused.length}):`);
  for (const [type, name] of unused) console.log(`  - ${type} ${name}`);
}
console.log("\ncounts are heuristic matches on log text; treat them as signal, not exact telemetry.");
