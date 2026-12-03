#!/usr/bin/env node
// Report which skills and agents actually get used, from harness session logs.
// Heuristic: it matches delegation and skill markers, not a semantic analysis.
//
//   node scripts/usage.mjs
//   node scripts/usage.mjs --days 30
//   node scripts/usage.mjs --source codex
//   node scripts/usage.mjs --unused
//   node scripts/usage.mjs --deprecated
//   node scripts/usage.mjs --json
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { names } from "./lib/catalog.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import * as evidence from "./lib/evidence.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/usage.mjs",
  summary: "Report which skills and agents the session logs mention (heuristic).",
  flags: ["json", "unused", "deprecated"],
  options: {
    days: { label: "<n>", default: "0" },
    source: { label: "<claude|codex|all>", default: "all" },
  },
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const days = Number(args.options.days);
const cutoff = days > 0 ? Date.now() - days * 86_400_000 : 0;
const source = args.options.source;
const unusedOnly = args.flags.unused;

// Both harnesses write JSONL transcripts; only Claude's were read before, so a Codex
// session looked like "asset never used".
const SOURCES = {
  claude: {
    label: "claude",
    dir: path.join(os.homedir(), ".claude", "projects"),
  },
  codex: {
    label: "codex",
    dir: path.join(os.homedir(), ".codex", "sessions"),
  },
};

// "all" is not a key in SOURCES; rejecting it made the default value an error.
if (source !== "all" && !SOURCES[source]) {
  console.error(`error: unknown source "${source}" — expected ${Object.keys(SOURCES).join(", ")} or all`);
  process.exit(1);
}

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

if (files.length === 0) {
  console.log(`no transcripts found for ${source === "all" ? "either harness" : source}`);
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
const unused = targets.filter(([type, name]) => !stats.has(`${type}:${name}`));

if (args.flags.deprecated) {
  // Deprecation is a decision the Status column records; this is whether the asset is
  // still earning its place, so retiring stays reversible instead of a deletion.
  const deprecated = targets
    .map(([type, name]) => ({
      type,
      name,
      asset: type === "skill" ? `skills/${name}` : `agents/${name}.md`,
    }))
    .filter((item) => catalogueIndex.statusFor(item.asset) === "deprecated")
    .map((item) => ({ ...item, usage: stats.get(`${item.type}:${item.name}`) ?? null }));

  if (args.flags.json) {
    console.log(
      JSON.stringify(
        {
          scannedFiles: files.length,
          scannedLines: lines,
          deprecated: deprecated.map((item) => ({ asset: item.asset, hits: item.usage?.count ?? 0, last: date(item.usage?.last ?? 0) })),
        },
        null,
        2,
      ),
    );
    process.exit(0);
  }
  console.log(`scanned ${files.length} transcript file(s) from ${source}, ${lines} line(s)\n`);
  if (deprecated.length === 0) {
    console.log("no asset is marked deprecated in INDEX.md");
    process.exit(0);
  }
  for (const item of deprecated) {
    const last = item.usage ? date(item.usage.last) : "never mentioned";
    console.log(`  ${item.asset.padEnd(32)} ${String(item.usage?.count ?? 0).padStart(5)} hit(s)  ${last}`);
  }
  console.log(
    "\nan asset still in use is worth un-deprecating instead of removing; nothing is deleted here.",
  );
  process.exit(0);
}

if (unusedOnly) {
  // "Never mentioned" only means something next to the rest of the evidence: an asset
  // no profile selects and that no eval has tested is a deletion candidate.
  const candidates = unused.map(([type, name]) => {
    const assetPath = type === "skill" ? `skills/${name}` : `agents/${name}.md`;
    const claimed = catalogueIndex.harnessesFor(assetPath);
    return {
      type,
      name,
      asset: assetPath,
      hasResult: evidence.has(type, name),
      harnesses: claimed === null ? "any harness" : claimed.join(", "),
    };
  });

  if (args.flags.json) {
    console.log(JSON.stringify({ scannedFiles: files.length, scannedLines: lines, unused: candidates }, null, 2));
    process.exit(0);
  }
  console.log(
    `scanned ${files.length} transcript file(s) from ${source}, ${lines} line(s)${days ? `, last ${days} day(s)` : ""}\n`,
  );
  if (candidates.length === 0) {
    console.log("every asset is mentioned at least once");
    process.exit(0);
  }
  console.log(`${candidates.length} asset(s) never mentioned:\n`);
  for (const item of candidates) {
    console.log(`  ${item.asset.padEnd(32)} ${item.harnesses}`);
  }
  // The evidence gap is one fact about the set, not a label repeated on every row.
  const recorded = candidates.filter((item) => item.hasResult).length;
  console.log(
    recorded === 0
      ? "\nnone of these has a recorded eval result yet: node scripts/evals.mjs record <task>"
      : `\n${recorded} of ${candidates.length} has a recorded eval result`,
  );
  console.log(
    "\nweigh these before deleting: an asset used in another harness, or one whose description is\n" +
      "wrong rather than its content, looks unused here too. Check profiles/ before removing one.",
  );
  process.exit(0);
}

if (args.flags.json) {
  console.log(JSON.stringify({ scannedFiles: files.length, scannedLines: lines, usage: rows }, null, 2));
  process.exit(0);
}

console.log(
  `scanned ${files.length} transcript file(s) from ${source}, ${lines} line(s)${days ? ` from the last ${days} day(s)` : ""}\n`,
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

if (unused.length) {
  console.log(`\nnever mentioned (${unused.length}) — node scripts/usage.mjs --unused for details:`);
  for (const [type, name] of unused) console.log(`  - ${type} ${name}`);
}
console.log("\ncounts are heuristic matches on log text; treat them as signal, not exact telemetry.");
