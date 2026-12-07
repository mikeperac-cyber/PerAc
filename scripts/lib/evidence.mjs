// Eval results as data: which assets have evidence, which tasks have none.
//
// `evals/README.md` says a skill change should come with a recorded result, and the
// convention is "two clean wins keep the asset". Nothing could read those results:
// `evals/results/` did not exist and the rule lived only in prose. check.mjs, usage.mjs
// and evals.mjs now agree on what a recorded result is by asking this module.

import fs from "node:fs";
import path from "node:path";
import { root, frontmatter } from "./workspace.mjs";
import { names, pathOf } from "./catalog.mjs";

export const DIR = path.join(root, "evals", "results");

// The same window the usage scan uses: evidence older than this stops proving that an
// asset still works today.
export const STALE_DAYS = 90;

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

/**
 * Every skill and agent with how its evidence is met:
 * { path, state, lastResult, stale }, where state is "result" | "task" | "waiver" | "none".
 *
 * A waiver used to be visible only as the absence of a problem, so an asset somebody
 * decided to leave untested read exactly like one nobody had noticed. A recorded result
 * is evidence only while it is fresh: older than `days`, it stops counting, the asset
 * falls back to a task or a waiver, and `stale` names it for the report.
 *
 * `now` is injectable so a test can age the results instead of the calendar.
 */
export function coverage({ days = STALE_DAYS, now = Date.now() } = {}) {
  const tasked = taskedAssets();
  const latest = new Map();
  for (const result of results()) {
    if (!result.asset || !result.date) continue;
    const time = Date.parse(result.date);
    if (!Number.isFinite(time)) continue;
    const seen = latest.get(result.asset);
    if (!seen || time > seen.time) latest.set(result.asset, { time, date: result.date });
  }
  const cutoff = days > 0 ? now - days * 86_400_000 : 0;
  return ["skill", "agent"].flatMap((type) =>
    names(type).map((name) => {
      const dir = type === "skill" ? "skills" : "agents";
      const key = `${dir}/${name}`;
      const entry = type === "skill" ? path.join(root, "skills", name, "SKILL.md") : path.join(root, "agents", `${name}.md`);
      const last = latest.get(key) ?? null;
      const fresh = last !== null && (cutoff === 0 || last.time >= cutoff);
      const waived = String(frontmatter(entry)?.evals ?? "").trim().toLowerCase() === "none";
      const state = fresh ? "result" : tasked.has(key) ? "task" : waived ? "waiver" : "none";
      return { path: pathOf(type, name), state, lastResult: last ? last.date : null, stale: last !== null && !fresh };
    }),
  );
}
