#!/usr/bin/env node
// Run the skill pipeline as files: one markdown step per skill, each reading the last.
//
//   node scripts/flow.mjs new login-rework        # scaffold .flow/login-rework/
//   node scripts/flow.mjs status login-rework     # where the run has got to
//   node scripts/flow.mjs list
//   node scripts/flow.mjs new x --dir ../my-app/.flow
import path from "node:path";
import { parseOrExit } from "./lib/cli.mjs";
import { SLUG, scaffold, status, next, flows } from "./lib/flow.mjs";

const SPEC = {
  name: "scripts/flow.mjs",
  summary: "Scaffold and track one run of the skill pipeline as a folder of step files.",
  flags: ["json"],
  options: { dir: { label: "<path>", default: ".flow" } },
  names: ["command", "slug"],
  min: 1,
  max: 2,
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const [command, slug] = args.positionals;
// Relative to where you run it, not to this repo: the run belongs to the project being worked on.
const dir = path.resolve(process.cwd(), args.options.dir);

const fail = (message, code = 1) => {
  console.error(`error: ${message}`);
  process.exit(code);
};
const needSlug = () => {
  if (!slug) fail(`${command} needs a name — node scripts/flow.mjs ${command} <name>`, 2);
  if (!SLUG.test(slug)) fail(`name "${slug}" must be lowercase letters, digits and hyphens`, 2);
};

if (command === "new") {
  needSlug();
  let files;
  try {
    files = scaffold(dir, slug);
  } catch (error) {
    fail(error.message);
  }
  console.log(`scaffolded ${files.length} file(s) in ${path.join(dir, slug)}`);
  console.log(`\nfill in 00-brief.md, then run each step's skill in order: ${files[1]} first.`);
  console.log(`track it with: node scripts/flow.mjs status ${slug}`);
} else if (command === "status") {
  needSlug();
  let steps;
  try {
    steps = status(dir, slug);
  } catch (error) {
    fail(error.message);
  }
  const upNext = next(steps);
  if (args.flags.json) {
    console.log(JSON.stringify({ slug, steps, next: upNext?.file ?? null }, null, 2));
  } else {
    const mark = { todo: "○", doing: "◐", done: "●" };
    for (const step of steps) {
      console.log(`  ${mark[step.state]} ${step.file.padEnd(34)} ${step.state.padEnd(6)} ${step.words} word(s)`);
      if (step.problem) console.log(`      ! ${step.problem}`);
    }
    console.log(upNext ? `\nnext: ${upNext.file}  (skills/${upNext.skill})` : "\nevery step is done");
  }
  process.exit(steps.some((step) => step.problem) ? 1 : 0);
} else if (command === "list") {
  const found = flows(dir);
  if (args.flags.json) console.log(JSON.stringify(found));
  else console.log(found.length ? found.join("\n") : `no flows under ${dir} — node scripts/flow.mjs new <name>`);
} else {
  fail(`unknown command "${command}" — expected new, status or list`, 2);
}
