#!/usr/bin/env node
// Apply the canonical harness config in this repo to the live harness, additively.
// Canonical keys win; keys only the live file has are preserved; arrays are replaced.
//
//   node scripts/harness.mjs diff claude            # show what would change
//   node scripts/harness.mjs apply claude           # dry run
//   node scripts/harness.mjs apply claude --apply   # write, keeping a backup
//   node scripts/harness.mjs apply codex --dest ./AGENTS.md --apply
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { root, readJson } from "./lib/workspace.mjs";

const flags = process.argv.slice(2);
const positionals = flags.filter((arg, i) => !arg.startsWith("--") && !(i > 0 && flags[i - 1].startsWith("--")));
const command = positionals[0];
const target = positionals[1] ?? "claude";
const has = (flag) => flags.includes(flag);
const value = (flag, fallback) => {
  const i = flags.indexOf(flag);
  return i === -1 ? fallback : flags[i + 1];
};
const apply = has("--apply");
const force = has("--force");

const fail = (message) => {
  console.error(`error: ${message}`);
  process.exit(1);
};

const isObject = (v) => v !== null && typeof v === "object" && !Array.isArray(v);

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
    console.log(`${dest} does not exist. \`apply ${target}\` would create it from the canonical config.`);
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
    console.log(`\ndry run — run: node scripts/harness.mjs apply ${target} --apply`);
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
      console.log(`${dest} does not exist — \`apply codex --apply\` would create it from the sample`);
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

if (!command || !["diff", "apply"].includes(command)) {
  fail("usage: node scripts/harness.mjs <diff|apply> [claude|codex] [--apply] [--dest <path>]");
}

if (target === "claude") {
  runJson(path.resolve(value("--dest", path.join(os.homedir(), ".claude", "settings.json"))));
} else if (target === "codex") {
  runCodex(path.resolve(value("--dest", path.join(process.cwd(), "AGENTS.md"))));
} else {
  fail(`unknown harness "${target}" — expected claude or codex`);
}
