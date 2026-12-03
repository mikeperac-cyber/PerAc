#!/usr/bin/env node
// Print the workspace verdict. The rules themselves live in lib/checks.mjs, which is the
// same value `bin/perac report` draws its page from: one set of findings, two surfaces.
//
//   node scripts/check.mjs
//   node scripts/check.mjs --quiet   # only print on failure
//   node scripts/check.mjs --json    # the same verdict, for editors and hooks
import { findings } from "./lib/checks.mjs";

const quiet = process.argv.includes("--quiet");
// --json is for editors and hooks: same findings, scraped without prose.
const json = process.argv.includes("--json");

const { assets: assetCount, problems, warnings, notes } = findings();

if (json) {
  console.log(
    JSON.stringify(
      { ok: problems.length === 0, assets: assetCount, problems, warnings, notes },
      null,
      2,
    ),
  );
  process.exit(problems.length > 0 ? 1 : 0);
}

if (problems.length > 0) {
  for (const problem of problems) console.error(`✗ ${problem}`);
  console.error(`\n${problems.length} problem(s) in ${assetCount} asset(s).`);
  process.exit(1);
}

if (!quiet) {
  for (const warning of warnings) console.warn(`! ${warning}`);
  console.log(`✓ ${assetCount} asset(s) valid${warnings.length ? `, ${warnings.length} warning(s)` : ""}`);
  // The evidence gap is a standing state, not a problem: one line, at the end.
  for (const note of notes) console.log(`\n${note}`);
}
