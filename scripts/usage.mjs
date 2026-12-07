#!/usr/bin/env node
// Report which skills and agents the harness logs record as loaded, from the tool calls
// the harnesses wrote down. A mention in prose is not a use, so neither counts.
//
//   node scripts/usage.mjs
//   node scripts/usage.mjs --days 30
//   node scripts/usage.mjs --source codex
//   node scripts/usage.mjs --unused
//   node scripts/usage.mjs --unused --stale 90d
//   node scripts/usage.mjs --unused --strict      # exit 1 while an active asset is unused
//   node scripts/usage.mjs --deprecated
//   node scripts/usage.mjs --json
import { names } from "./lib/catalog.mjs";
import { scan, sources } from "./lib/usage.mjs";
import * as catalogueIndex from "./lib/index.mjs";
import * as evidence from "./lib/evidence.mjs";
import { parseOrExit } from "./lib/cli.mjs";
import { parseDuration } from "./lib/text.mjs";

const SPEC = {
  name: "scripts/usage.mjs",
  summary: "Report which skills and agents the harness logs record as loaded.",
  flags: ["json", "unused", "deprecated", "strict"],
  options: {
    days: { label: "<n>", default: "0" },
    stale: { label: "<n[d|w|m|y]>", default: "0" },
    source: { label: "<claude|codex|all>", default: "all" },
  },
};

// "--stale 90d" reads better than "--stale 90" and survives the unit being wrong later.
function duration(value) {
  const days = parseDuration(value);
  if (days === null) {
    console.error(`error: --stale "${value}" is not a duration — try 90, 30d, 12w, 6m or 1y`);
    process.exit(2);
  }
  return days;
}

const args = parseOrExit(process.argv.slice(2), SPEC);
const days = Number(args.options.days);
// NaN fails every `days > 0` test, so a typo used to scan everything and say nothing.
if (!Number.isFinite(days) || days < 0) {
  console.error(`error: --days "${args.options.days}" is not a number of days — try 30`);
  process.exit(2);
}
const source = args.options.source;
const staleDays = duration(args.options.stale);
const cutoff = staleDays > 0 ? Date.now() - staleDays * 86_400_000 : 0;
if (staleDays > 0 && !args.flags.unused && !args.flags.strict) {
  console.error("error: --stale narrows --unused — add --unused (or --strict) for the listing");
  process.exit(2);
}
// Parsing argv and exiting on a bad value is this file's job; the walk itself is not.
const unusedOnly = args.flags.unused || args.flags.strict;

// "all" is not a key in the sources; rejecting it made the default value an error.
if (source !== "all" && !sources.includes(source)) {
  console.error(`error: unknown source "${source}" — expected ${sources.join(", ")} or all`);
  process.exit(1);
}

// The walk itself lives in lib/usage.mjs: the page reads the same counts.
const scanned = scan({ days, source });
const fileCount = scanned.files;
const lines = scanned.lines;

if (fileCount === 0) {
  if (args.flags.json) {
    const empty = args.flags.deprecated
      ? { scannedFiles: 0, scannedLines: 0, deprecated: [] }
      : unusedOnly
        ? { scannedFiles: 0, scannedLines: 0, staleDays, unused: [] }
        : { scannedFiles: 0, scannedLines: 0, usage: [] };
    console.log(JSON.stringify(empty, null, 2));
  } else {
    console.log(`no transcripts found for ${source === "all" ? "either harness" : source}`);
  }
  process.exit(0);
}

const rows = scanned.rows;
const stats = new Map(rows.map((row) => [`${row.type}:${row.name}`, row]));
const targets = [
  ...names("skill").map((name) => ["skill", name]),
  ...names("agent").map((name) => ["agent", name]),
];
const date = (time) => (time ? new Date(time).toISOString().slice(0, 10) : "—");
// A use is a recorded call. With --stale, an old last use counts as unused too, which is
// the question a pruning pass actually asks.
const unused = targets.filter(([type, name]) => {
  const row = stats.get(`${type}:${name}`);
  if (!row) return true;
  return cutoff > 0 && row.last > 0 && row.last < cutoff;
});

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
          scannedFiles: fileCount,
          scannedLines: lines,
          deprecated: deprecated.map((item) => ({ asset: item.asset, hits: item.usage?.count ?? 0, last: date(item.usage?.last ?? 0) })),
        },
        null,
        2,
      ),
    );
    process.exit(0);
  }
  console.log(`scanned ${fileCount} transcript file(s) from ${source}, ${lines} line(s)\n`);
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
  // "No recorded use" only means something next to the rest of the evidence: an asset
  // no profile selects and that no eval has tested is a deletion candidate.
  const candidates = unused.map(([type, name]) => {
    const assetPath = type === "skill" ? `skills/${name}` : `agents/${name}.md`;
    const claimed = catalogueIndex.harnessesFor(assetPath);
    const usage = stats.get(`${type}:${name}`) ?? null;
    return {
      type,
      name,
      asset: assetPath,
      status: catalogueIndex.statusFor(assetPath) ?? "active",
      hits: usage?.count ?? 0,
      last: usage?.last ? date(usage.last) : null,
      hasResult: evidence.has(type, name),
      harnesses: claimed === null ? "any harness" : claimed.join(", "),
    };
  });

  const active = candidates.filter((item) => item.status === "active");
  if (args.flags.json) {
    console.log(
      JSON.stringify(
        { scannedFiles: fileCount, scannedLines: lines, staleDays, unused: candidates },
        null,
        2,
      ),
    );
    if (args.flags.strict && active.length > 0) {
      console.error(`--strict: ${active.length} active asset(s) with no recorded use`);
      process.exit(1);
    }
    process.exit(0);
  }
  console.log(
    `scanned ${fileCount} transcript file(s) from ${source}, ${lines} line(s)${days ? `, last ${days} day(s)` : ""}\n`,
  );
  if (candidates.length === 0) {
    console.log(staleDays > 0 ? `every asset was used in the last ${staleDays} day(s)` : "every asset has a recorded use");
    process.exit(0);
  }
  console.log(`${candidates.length} asset(s) with no recorded use${staleDays ? ` in ${staleDays} day(s)` : ""}:\n`);
  for (const item of candidates) {
    const last = item.last ? `last used ${item.last}` : "never";
    console.log(`  ${item.asset.padEnd(32)} ${item.status.padEnd(10)} ${last.padEnd(22)} ${item.harnesses}`);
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
  // --strict is the gate form: the listing is the explanation, the exit code the verdict.
  if (args.flags.strict && active.length > 0) {
    console.error(`\n--strict: ${active.length} active asset(s) with no recorded use`);
    process.exit(1);
  }
  process.exit(0);
}

if (args.flags.json) {
  console.log(JSON.stringify({ scannedFiles: fileCount, scannedLines: lines, usage: rows }, null, 2));
  process.exit(0);
}

console.log(
  `scanned ${fileCount} transcript file(s) from ${source}, ${lines} line(s)${days ? ` from the last ${days} day(s)` : ""}\n`,
);
if (rows.length === 0) {
  console.log("no skill or agent was loaded in these transcripts");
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
  console.log(`\nno recorded use (${unused.length}) — node scripts/usage.mjs --unused for details:`);
  for (const [type, name] of unused) console.log(`  - ${type} ${name}`);
}
console.log("\ncounts are tool calls the harness recorded; a skill named in prose is not a use.");
