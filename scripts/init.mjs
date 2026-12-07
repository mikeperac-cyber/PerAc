#!/usr/bin/env node
// Make a fresh clone work: link the assets, enable the pre-commit hook, then prove the
// wiring with doctor and check. Every step is an existing command — this is the order and
// the one verdict, not a second implementation of linking.
//
//   node scripts/init.mjs                  # dry run: what would change
//   node scripts/init.mjs --apply
//   node scripts/init.mjs --target codex --apply
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { root } from "./lib/workspace.mjs";
import { parseOrExit } from "./lib/cli.mjs";
import { plan as hookPlan } from "./lib/hook.mjs";
import { names as targetNames } from "./lib/harness-target.mjs";

const SPEC = {
  name: "scripts/init.mjs",
  summary: "Wire a clone: link the assets, enable the pre-commit hook, then verify with doctor and check.",
  flags: ["apply", "force"],
  options: {
    target: { label: "<claude|codex>", default: "claude" },
    profile: { label: "<name>" },
    dest: { label: "<path>" },
  },
};

const args = parseOrExit(process.argv.slice(2), SPEC);
const apply = args.flags.apply;
const targetName = args.options.target;

// Rejected before anything prints: a header that says "wiring for bogus" and then fails
// three steps later reads as though something was started.
if (!targetNames.includes(targetName)) {
  console.error(`error: unknown target "${targetName}" — expected ${targetNames.join(" or ")}`);
  process.exit(2);
}

// One place that shells out, so a failed step is reported consistently.
function git(...argv) {
  const result = spawnSync("git", argv, { cwd: root, encoding: "utf8" });
  return { ok: result.status === 0, out: (result.stdout ?? "").trim(), err: (result.stderr ?? "").trim() };
}

const inGit = git("rev-parse", "--git-dir").ok;

/* -------------------------------------------------------------- pre-commit */

// The hook ships with the repo but nothing turns it on: core.hooksPath is per clone, so
// the README's promise was only true on machines that remembered one git config line.
const hookFile = path.join(root, "hooks", "pre-commit");
const configured = inGit ? git("config", "--get", "core.hooksPath") : { ok: false, out: "" };
const hook = hookPlan({
  hasHook: fs.existsSync(hookFile),
  inGit,
  hooksPath: configured.ok ? configured.out : "",
});
const enableHook = hook.action === "enable";

let failed = 0;
let hookEnabled = false;
console.log(`wiring ${root} for ${targetName}${apply ? "" : " (dry run)"}`);
if (enableHook && apply) {
  const result = git("config", "core.hooksPath", "hooks");
  if (result.ok) {
    hookEnabled = true;
    console.log("✓ pre-commit hook enabled (core.hooksPath = hooks)");
  } else {
    failed += 1;
    console.error(`✗ could not enable the hook: ${result.err || "git config failed"}`);
  }
} else if (enableHook) {
  console.log(`· would enable the pre-commit hook: git config core.hooksPath hooks`);
} else {
  console.log(`· ${hook.line}`);
}

/* ----------------------------------------------------------------- steps */

// link, doctor and check each own their spec; init only decides the order and adds the
// flags that apply to them. check.mjs takes no harness flags — it validates the repo,
// not a link — so it is called without them.
const targetArgs = ["--target", targetName];
if (args.options.dest) targetArgs.push("--dest", args.options.dest);

const step = (label, script, extra = []) => {
  console.log(`\n── ${label}`);
  const result = spawnSync(process.execPath, [path.join(root, "scripts", script), ...extra], {
    stdio: "inherit",
  });
  if (result.status !== 0) failed += 1;
};

const linkArgs = [...targetArgs];
if (args.flags.force) linkArgs.push("--force");
if (args.options.profile) linkArgs.push("--profile", args.options.profile);
if (apply) linkArgs.push("--apply");
step(apply ? "link the assets" : "link the assets (dry run)", "link.mjs", linkArgs);
step("verify the wiring", "doctor.mjs", [...targetArgs]);
step("validate the tree", "check.mjs");

if (failed) {
  console.error(`\n${failed} step(s) failed.`);
  process.exit(1);
}
if (!apply) {
  console.log("\ndry run — nothing changed. Re-run with --apply to wire this clone.");
} else {
  const hookNote = hook.action === "done" ? "hook already on" : hookEnabled ? "hook enabled" : "hook left as-is";
  console.log(`\n✓ workspace wired: links in place, ${hookNote}, tree valid.`);
}
