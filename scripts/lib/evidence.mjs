// Eval results as data: which assets have evidence, which tasks have none.
//
// `evals/README.md` says a skill change should come with a recorded result, and the
// convention is "two clean wins keep the asset". Nothing could read those results:
// `evals/results/` did not exist and the rule lived only in prose. check.mjs, usage.mjs
// and evals.mjs now agree on what a recorded result is by asking this module.

import fs from "node:fs";
import path from "node:path";
import { root, frontmatter } from "./workspace.mjs";

export const DIR = path.join(root, "evals", "results");

export function files() {
  if (!fs.existsSync(DIR)) return [];
  return fs.readdirSync(DIR).filter((file) => file.endsWith(".md")).sort();
}

/**
 * One entry per recorded result: { task, asset, date, model, harness, file }.
 *
 * `model` and `harness` are what make a result comparable: "two clean wins keep the
 * asset" only means something if both runs used the same model in the same harness.
 */
export function results() {
  return files().map((file) => {
    const meta = frontmatter(path.join(DIR, file)) ?? {};
    const stem = file.replace(/\.md$/, "");
    const match = stem.match(/^(.*)-(\d{4}-\d{2}-\d{2})$/);
    return {
      task: meta.task ?? (match ? match[1] : stem),
      asset: meta.asset ?? "",
      date: meta.recorded ?? (match ? match[2] : ""),
      model: meta.model ?? "",
      harness: meta.harness ?? "",
      file: `evals/results/${file}`,
    };
  });
}

/** The asset paths (`skills/<name>`, `agents/<name>`) that have at least one result. */
export function assetPaths() {
  return new Set(results().map((result) => result.asset).filter(Boolean));
}

export function has(type, name) {
  return assetPaths().has(type === "skill" ? `skills/${name}` : `agents/${name}`);
}

/** The tasks in evals/tasks/: { task, asset } read from each file's frontmatter. */
export function tasks() {
  const tasksDir = path.join(root, "evals", "tasks");
  if (!fs.existsSync(tasksDir)) return [];
  return fs
    .readdirSync(tasksDir)
    .filter((file) => file.endsWith(".md"))
    .map((file) => ({
      task: file.replace(/\.md$/, ""),
      asset: String(frontmatter(path.join(tasksDir, file))?.asset ?? ""),
    }));
}

/** Asset paths a task names — one of the ways eval coverage is met. */
export function taskedAssets() {
  return new Set(tasks().map((entry) => entry.asset).filter(Boolean));
}

/** Tasks in evals/tasks/ with no recorded result yet — what check notes. */
export function tasksWithoutResults() {
  const recorded = new Set(results().map((result) => result.task));
  return tasks()
    .map((entry) => entry.task)
    .filter((task) => !recorded.has(task))
    .sort();
}

export function resultFile(task, date = new Date().toISOString().slice(0, 10)) {
  return path.join(DIR, `${task}-${date}.md`);
}
