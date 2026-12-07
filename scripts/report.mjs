#!/usr/bin/env node
// Write the workspace report as one self-contained HTML file, or its snapshot as JSON.
//
// The page is rendered fully before anything is written, so a failure leaves no
// half-written file. `serve.mjs` renders the same document from the same two modules.
//
//   node scripts/report.mjs
//   node scripts/report.mjs --layout editorial --out site/report.html
//   node scripts/report.mjs --usage        # also scan transcripts (slow)
//   node scripts/report.mjs --links        # also read the harness links (machine-specific)
//   node scripts/report.mjs --json         # the same snapshot, stable, for a committed baseline
//   node scripts/report.mjs --baseline last.json   # the page, with what changed since
import fs from "node:fs";
import path from "node:path";
import { parseOrExit } from "./lib/cli.mjs";
import { diffSnapshots, snapshot } from "./lib/report-data.mjs";
import { render } from "./lib/report.mjs";
import { health } from "./lib/link-health.mjs";

const SPEC = {
  name: "scripts/report.mjs",
  summary: "Write the workspace report as one HTML file, or its snapshot as JSON.",
  flags: ["usage", "json", "links"],
  options: {
    layout: { label: "<signal|editorial>", default: "signal" },
    out: { label: "<path>", default: "report.html" },
    baseline: { label: "<path>" },
  },
};

const { flags, options } = parseOrExit(process.argv.slice(2), SPEC);

if (options.layout !== "signal" && options.layout !== "editorial") {
  console.error(`error: unknown layout "${options.layout}" — expected signal or editorial`);
  process.exit(1);
}

const data = snapshot({ usage: flags.usage, links: flags.links ? health() : null });

if (options.baseline) {
  let previous;
  try {
    previous = JSON.parse(fs.readFileSync(options.baseline, "utf8"));
  } catch (error) {
    console.error(`error: cannot read baseline ${options.baseline} (${error.message})`);
    process.exit(1);
  }
  data.since = diffSnapshots(previous, data);
}

// JSON first: a snapshot is what a caller diffing two runs wants, not an HTML file.
if (flags.json) {
  console.log(JSON.stringify(data, null, 2));
  process.exit(0);
}

// Render before writing: an unwritable path fails with no output file at all.
const html = render(data, { layout: options.layout });

try {
  fs.mkdirSync(path.dirname(path.resolve(options.out)), { recursive: true });
  fs.writeFileSync(options.out, html);
} catch (error) {
  console.error(`error: cannot write ${options.out} (${error.message})`);
  process.exit(1);
}

console.log(options.out);
