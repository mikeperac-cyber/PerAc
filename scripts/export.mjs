#!/usr/bin/env node
// Write the catalogue in another harness's format, from the one source of skills.
//
//   node scripts/export.mjs cursor                       # dist/export/cursor/.cursor/rules/*.mdc
//   node scripts/export.mjs agents-md --out ../my-app    # ../my-app/AGENTS.md
//   node scripts/export.mjs gemini --profile build
import path from "node:path";
import { root, rel } from "./lib/workspace.mjs";
import { parseOrExit } from "./lib/cli.mjs";
import { ProfileError } from "./lib/profiles.mjs";
import { TARGETS, collect, render, write } from "./lib/export.mjs";

const SPEC = {
  name: "scripts/export.mjs",
  summary: `Export skills for another harness: ${Object.keys(TARGETS).join(", ")}.`,
  options: {
    out: { label: "<dir>" },
    profile: { label: "<name>" },
  },
  names: ["target"],
  min: 1,
  max: 1,
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const [target] = args.positionals;
if (!Object.hasOwn(TARGETS, target)) {
  console.error(`error: unknown target "${target}" — expected one of:`);
  for (const [name, what] of Object.entries(TARGETS)) console.error(`  ${name.padEnd(10)} ${what}`);
  process.exit(1);
}

let items;
try {
  items = collect({ profile: args.options.profile });
} catch (error) {
  if (!(error instanceof ProfileError)) throw error;
  console.error(`error: ${error.message}`);
  process.exit(1);
}
if (items.length === 0) {
  console.error("error: nothing to export — every asset is deprecated or the profile selects none");
  process.exit(1);
}

// dist/ is gitignored, so the default never leaves a generated file in the tree.
const outDir = path.resolve(args.options.out ?? path.join(root, "dist", "export", target));
const written = write(outDir, render(target, items));
console.log(`exported ${items.length} asset(s) as ${target} → ${written.length} file(s)`);
for (const file of written.slice(0, 20)) console.log(`  ${path.relative(process.cwd(), file) || rel(file)}`);
if (written.length > 20) console.log(`  … and ${written.length - 20} more`);
