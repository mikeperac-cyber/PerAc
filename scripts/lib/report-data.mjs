// The page's one snapshot of the workspace.
//
// This is the only module on the page path that reads files: `report.mjs` renders what
// `snapshot()` hands it, so the page and the commands answer from the same sources —
// `findings()`, `graph()`, `INDEX.md`, the catalogue and the eval results.
//
// `usage` stays false by default: scanning transcripts is the slow, optional part, so a
// row's `lastMentioned` is null unless the caller asked for it.

import * as catalog from "./catalog.mjs";
import * as index from "./index.mjs";
import * as evidence from "./evidence.mjs";
import * as harnessTarget from "./harness-target.mjs";
import { findings } from "./checks.mjs";
import { graph } from "./pipeline.mjs";
import { scan } from "./usage.mjs";

/**
 * snapshot({ usage = false } = {}) →
 * { stats, findings, pipeline, evals, catalogue }
 *
 * `stats` counts the workspace, `findings` is the checker's own result, `pipeline` is the
 * skill graph, `evals` the recorded results as { task, asset, recorded, model, harness },
 * and `catalogue` one row per `INDEX.md` entry with its harnesses and status.
 */
export function snapshot({ usage = false } = {}) {
  const assets = catalog.assets();
  const report = findings();
  const rows = index.rows();
  const results = evidence.results();
  // The transcript walk reads the home directory: only do it when asked.
  const mentioned = usage
    ? new Map(scan({ days: 0, source: "all" }).rows.map((row) => [`${row.type}:${row.name}`, row.last]))
    : null;
  const dayOf = (time) => (time ? new Date(time).toISOString().slice(0, 10) : null);

  return {
    stats: {
      assets: report.assets,
      skills: assets.filter((asset) => asset.type === "skill").length,
      harnesses: harnessTarget.names.length,
      problems: report.problems.length,
    },
    findings: { problems: report.problems, warnings: report.warnings, notes: report.notes },
    pipeline: graph(),
    evals: results.map((result) => ({
      task: result.task,
      asset: result.asset,
      recorded: result.date,
      model: result.model,
      harness: result.harness,
    })),
    // How much of the eval surface is actually recorded: a page that said only
    // "1 result" read as though the workspace were covered when one task was.
    evalTasks: evidence.tasks().length,
    evalsUnrecorded: evidence.tasksWithoutResults(),
    catalogue: rows.map((row) => ({
      type: row.type,
      name: row.name,
      path: row.path,
      description: catalog.describe(row.type, row.name) || row.description,
      harnesses: index.harnessesFor(row.path),
      status: row.status,
      lastMentioned: mentioned ? dayOf(mentioned.get(`${row.type}:${row.name}`)) : null,
    })),
  };
}
