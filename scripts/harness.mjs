#!/usr/bin/env node
// Apply the canonical harness config in this repo to the live harness, additively.
// Canonical keys win; keys only the live file has are preserved; arrays are replaced.
//
//   node scripts/harness.mjs diff claude            # show what would change
//   node scripts/harness.mjs apply claude           # dry run
//   node scripts/harness.mjs apply claude --apply   # write, keeping a backup
//   node scripts/harness.mjs apply codex --dest ./AGENTS.md --apply
import fs from "node:fs";
import path from "node:path";
import { root, readJson } from "./lib/workspace.mjs";
import { target } from "./lib/harness-target.mjs";
import { parseOrExit } from "./lib/cli.mjs";

const SPEC = {
  name: "scripts/harness.mjs",
  summary: "Apply the canonical harness config in this repo to the live harness, additively. Dry run unless --apply.",
  flags: ["apply", "force"],
  options: { dest: { label: "<path>" } },
  names: ["command", "harness"],
  min: 1,
  max: 2,
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const [command, targetName = "claude"] = args.positionals;
const apply = args.flags.apply;
const force = args.flags.force;

const fail = (message) => {
  console.error(`error: ${message}`);
  process.exit(1);
};

const isObject = (value) => value !== null && typeof value === "object" && !Array.isArray(value);

function merge(base, overlay, prefix = "", changes = []) {
  if (!isObject(overlay)) {
    if (JSON.stringify(base) !== JSON.stringify(overlay)) changes.push(prefix || "(root)");
    return overlay;
  }
  const out = isObject(base) ? { ...base } : {};
  for (const [key, value] of Object.entries(overlay)) {
    out[key] = merge(out[key], value, prefix ? `${prefix}.${key}` : key, changes);
  }
  return out;
}

function canonicalClaude() {
  const settings = readJson(path.join(root, "harness", "claude", "settings.json"));
  if (!settings) fail("harness/claude/settings.json is missing or invalid");
  const hooks = readJson(path.join(root, "harness", "claude", "hooks.example.json"), {});
  const merged = merge(settings, hooks);
  // Machine-specific overlay, gitignored.
  const local = readJson(path.join(root, "harness", "claude", "settings.local.json"), null);
  return local ? merge(merged, local) : merged;
}

function runJson(dest) {
  if (!fs.existsSync(dest) && command === "diff") {
    console.log(`${dest} does not exist. \`apply ${targetName}\` would create it from the canonical config.`);
  }
  const current = readJson(dest, {});
  const changes = [];
  const merged = merge(current, canonicalClaude(), "", changes);

  if (changes.length === 0) {
    console.log(`${dest} already matches the canonical config`);
    return;
  }
  console.log(`${changes.length} key(s) to update in ${dest}:`);
  for (const key of changes) console.log(`  ~ ${key}`);

  if (command === "diff") {
    console.log(`\ndry run — run: node scripts/harness.mjs apply ${targetName} --apply`);
    return;
  }
  if (!apply) {
    console.log(`\ndry run — add --apply to write (a timestamped .bak is kept)`);
    return;
  }

  fs.mkdirSync(path.dirname(dest), { recursive: true });
  if (fs.existsSync(dest)) {
    const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
    fs.copyFileSync(dest, `${dest}.bak-${stamp}`);
    console.log(`backup: ${dest}.bak-${stamp}`);
  }
  fs.writeFileSync(dest, `${JSON.stringify(merged, null, 2)}\n`);
  console.log(`wrote ${dest}`);
}

function runCodex(dest) {
  const sample = path.join(root, "harness", "codex", "AGENTS.md");
  if (!fs.existsSync(sample)) fail("harness/codex/AGENTS.md is missing");
  const body = fs.readFileSync(sample, "utf8");

  if (!fs.existsSync(dest)) {
    if (command === "diff" || !apply) {
      console.log(`${dest} does not exist — \`apply ${targetName} --apply\` would create it from the sample`);
      return;
    }
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.writeFileSync(dest, body);
    console.log(`created ${dest}`);
    return;
  }

  const existing = fs.readFileSync(dest, "utf8");
  if (existing === body) {
    console.log(`${dest} already matches the sample`);
    return;
  }
  if (command === "diff" || !apply) {
    console.log(`${dest} differs from harness/codex/AGENTS.md`);
    console.log(`\ndry run — merge by hand, or add --apply --force to replace it (a .bak is kept)`);
    return;
  }
  if (!force) {
    console.log(`${dest} differs and was left untouched. Re-run with --force to replace it.`);
    return;
  }
  const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
  fs.copyFileSync(dest, `${dest}.bak-${stamp}`);
  fs.writeFileSync(dest, body);
  console.log(`replaced ${dest} (backup: ${dest}.bak-${stamp})`);
}

if (!["diff", "apply"].includes(command)) {
  fail(`unknown command "${command}" — expected diff or apply`);
}

let harness;
try {
  harness = target(targetName);
} catch (error) {
  fail(error.message);
}

// The target map knows where each harness keeps its config; --dest overrides it.
const override = args.options.dest ? path.resolve(args.options.dest) : null;
if (harness.settings) {
  runJson(override ?? harness.settings(harness.root()));
} else if (harness.instructions) {
  runCodex(override ?? harness.instructions());
} else {
  fail(`${targetName} has no config or instruction file to apply`);
}
