// Composing and placing one eval run. The verdict stays with a human: this brings the
// prompt to a harness and captures what came back, so the two runs of a task differ in
// exactly one thing — whether the asset was loaded.
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { root } from "./workspace.mjs";

/**
 * Run a harness CLI without a shell. On Windows, npm installs global CLIs as `.cmd`
 * shims that `spawnSync("claude", ...)` cannot execute directly; when `ENOENT` occurs,
 * resolve an `.exe` or unwrap an npm `.cmd` shim to its Node entrypoint so multi-line
 * prompts pass safely via `process.execPath` without shell metacharacter mangling.
 */
export function spawnHarness(command, argv, options = {}) {
  const first = spawnSync(command, argv, options);
  if (first.error?.code !== "ENOENT" || process.platform !== "win32") return first;

  const dirs = (process.env.PATH ?? "").split(path.delimiter).filter(Boolean);
  for (const dir of dirs) {
    const exe = path.join(dir, `${command}.exe`);
    if (fs.existsSync(exe)) return spawnSync(exe, argv, options);
    const cmd = path.join(dir, `${command}.cmd`);
    if (!fs.existsSync(cmd)) continue;
    try {
      const shim = fs.readFileSync(cmd, "utf8");
      const match = shim.match(/"%dp0%\\([^"]+\.(?:m?js|cjs))"/i);
      if (match) {
        const entry = path.join(dir, match[1]);
        if (fs.existsSync(entry)) return spawnSync(process.execPath, [entry, ...argv], options);
      }
    } catch {
      continue;
    }
  }
  return first;
}

/** Harnesses `evals run` can drive; the rest are graded by hand from `sheet`. */
export const HARNESSES = ["claude"];

/**
 * The argv for one call, or null for a harness that is not wired yet.
 *
 * A skill is context the harness injects, so the with-asset run appends it as a system
 * prompt: putting it in the user turn would test a prompt, not a skill.
 */
export function argvFor(harness, { model, prompt, systemPrompt = "" }) {
  if (harness !== "claude") return null;
  const argv = ["-p", prompt];
  if (model) argv.push("--model", model);
  if (systemPrompt) argv.push("--append-system-prompt", systemPrompt);
  return argv;
}

/** evals/runs/<task>/<timestamp>/ — one directory per pair of runs. */
export function runDir(taskName, when = new Date()) {
  const stamp = when.toISOString().replace(/[:.]/g, "-").replace("T", "_").slice(0, 19);
  return path.join(root, "evals", "runs", taskName, stamp);
}

/** The text a human would paste to reproduce the with-asset run by hand. */
export function withAssetPrompt(prompt, asset, skillText) {
  return `${prompt}\n\n---\n\n# Loaded skill: ${asset}\n\n${skillText}`;
}

export function writeRun(dir, name, { task, harness, model, exit, ms, stdout, stderr }) {
  fs.mkdirSync(dir, { recursive: true });
  const body = [
    `# ${name} — ${task}`,
    "",
    `- harness: ${harness}`,
    `- model: ${model}`,
    `- exit: ${exit}`,
    `- duration: ${(ms / 1000).toFixed(1)}s`,
    "",
    "## Output",
    "",
    stdout.trim() || "(no output)",
  ];
  if (stderr.trim()) body.push("", "## Stderr", "", stderr.trim());
  const file = path.join(dir, `${name}.md`);
  fs.writeFileSync(file, `${body.join("\n")}\n`);
  return file;
}
