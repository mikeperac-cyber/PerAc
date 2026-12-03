#!/usr/bin/env node
// Write the workspace report as one self-contained HTML file.
//
// The page is rendered fully before anything is written, so a failure leaves no
// half-written file. `serve.mjs` renders the same document from the same two modules.
//
//   node scripts/report.mjs
//   node scripts/report.mjs --layout editorial --out site/report.html
//   node scripts/report.mjs --usage        # also scan transcripts (slow)
import fs from "node:fs";
import { parseOrExit } from "./lib/cli.mjs";
import { snapshot } from "./lib/report-data.mjs";
import { render } from "./lib/report.mjs";

const SPEC = {
  name: "scripts/report.mjs",
  summary: "Write the workspace report as one HTML file.",
  flags: ["usage"],
  options: {
    layout: { label: "<signal|editorial>", default: "signal" },
    out: { label: "<path>", default: "report.html" },
  },
};

const { flags, options } = parseOrExit(process.argv.slice(2), SPEC);

if (options.layout !== "signal" && options.layout !== "editorial") {
  console.error(`error: unknown layout "${options.layout}" — expected signal or editorial`);
  process.exit(1);
}

// Render before writing: an unwritable path fails with no output file at all.
const html = render(snapshot({ usage: flags.usage }), { layout: options.layout });

try {
  fs.writeFileSync(options.out, html);
} catch {
  console.error(`error: cannot write ${options.out}`);
  process.exit(1);
}

console.log(options.out);
