// The page's one snapshot of the workspace.
//
// This is the only module on the page path that reads files: `report.mjs` renders what
// `snapshot()` hands it, so the page and the commands answer from the same sources —
// `findings()`, `graph()`, `INDEX.md`, the catalogue, the eval evidence and the budget.
//
// Two parts are machine-specific and therefore opt-in: the transcript walk (`usage`) and
// the harness links (`links`). A default snapshot depends only on the repo, which is what
// makes `report --json` a baseline you can compare across machines.

import * as catalog from "./catalog.mjs";
import * as index from "./index.mjs";
import * as evidence from "./evidence.mjs";
import * as harnessTarget from "./harness-target.mjs";
import * as budget from "./budget.mjs";
import { review } from "./checks.mjs";
import { graph } from "./pipeline.mjs";
import { scan } from "./usage.mjs";

// "Not used in 90 days" is the same window the pruning docs suggest; it is only a
// default, and the page says which window it used. Evidence expires on that window too,
// so the constant lives in `evidence.mjs` and both panels read it.
const STALE_DAYS = evidence.STALE_DAYS;

const dayOf = (time) => (time ? new Date(time).toISOString().slice(0, 10) : null);

/**
 * mentions({ days = 0, source = "all", roots = null } = {}) →
 * Map("skill:name" → { count, last })
 *
 * The transcript walk reads the home directory, so it is separate from `snapshot()`: a
 * server scans once at startup and passes the map in, instead of rescanning per request.
 * `roots` is `scan()`'s override, so a test can build the map from a fixture.
 */
export function mentions({ days = 0, source = "all", roots = null } = {}) {
  return new Map(
    scan({ days, source, roots }).rows.map((row) => [
      `${row.type}:${row.name}`,
      { count: row.count, last: dayOf(row.last) },
    ]),
  );
}

/**
 * snapshot({ usage = false, mentioned = null, links = null, now = Date.now() } = {}) →
 * { stats, findings, pipeline, evals, coverage, evidenceStale, catalogue, budget, stale, links }
 *
 * `mentions` is passed through when it already exists; `usage: true` scans for it.
 * `links` is the `link-health.health()` result, or null when the page should not read the
 * machine. `stale` is only meaningful next to a usage map, so it is null without one.
 * `now` is the clock both windows read, so a test can age the snapshot instead of the
 * calendar and the two panels cannot disagree about where the window ends.
 */
export function snapshot({ usage = false, mentioned = null, links = null, now = Date.now() } = {}) {
  const assets = catalog.assets();
  const checked = review();
  const rows = index.rows();
  const results = evidence.results();
  const coverage = evidence.coverage({ now });
  const looked = mentioned ?? (usage ? mentions() : null);
  const measured = budget.measure();
  const carried = budget.carried(measured);

  const catalogue = rows.map((row) => {
    const hit = looked ? looked.get(`${row.type}:${row.name}`) : null;
    return {
      type: row.type,
      name: row.name,
      path: row.path,
      description: catalog.describe(row.type, row.name) || row.description,
      harnesses: index.harnessesFor(row.path),
      status: row.status,
      lastMentioned: hit ? hit.last : null,
    };
  });

  const cutoff = now - STALE_DAYS * 86_400_000;
  const stale = looked
    ? {
        days: STALE_DAYS,
        rows: catalogue
          .filter(
            (row) =>
              row.status === "active" &&
              (row.lastMentioned === null || Date.parse(row.lastMentioned) < cutoff),
          )
          .map((row) => ({
            path: row.path,
            count: looked.get(`${row.type}:${row.name}`)?.count ?? 0,
            last: row.lastMentioned,
          })),
      }
    : null;

  return {
    stats: {
      assets: checked.assets,
      skills: assets.filter((asset) => asset.type === "skill").length,
      harnesses: harnessTarget.names.length,
      problems: checked.problems.length,
    },
    findings: {
      problems: checked.problems,
      warnings: checked.warnings,
      notes: checked.notes,
      details: checked.details,
    },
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
    // Each asset's evidence, so a written waiver is visible instead of absent, and an
    // old result is named rather than silently counted.
    coverage,
    evidenceStale: {
      days: STALE_DAYS,
      rows: coverage.filter((item) => item.stale).map((item) => ({ path: item.path, last: item.lastResult })),
    },
    catalogue,
    budget: {
      tokens: budget.total(carried),
      assets: carried.length,
      top: [...carried]
        .sort((a, b) => b.tokens - a.tokens || a.path.localeCompare(b.path))
        .slice(0, 5)
        .map((asset) => ({ path: asset.path, tokens: asset.tokens })),
      collisions: budget.collisions(carried, 0.5).slice(0, 10),
      profiles: budget.byProfile(measured),
    },
    stale,
    links,
  };
}

const count = (value) => (Array.isArray(value) ? value.length : Number(value) || 0);

// A snapshot carries each finding once, with its rule; the plain arrays are `check --json`.
const messages = (data) => (data?.findings?.details ?? []).map((item) => item.message);

const coverageOf = (snapshot) => {
  const counts = { result: 0, task: 0, waiver: 0, none: 0 };
  for (const item of snapshot?.coverage ?? []) counts[item.state] = (counts[item.state] ?? 0) + 1;
  return counts;
};

/**
 * diffSnapshots(previous, current) → what changed between two `report --json` snapshots.
 *
 * Counts are deltas; the lists name what moved. Both sides are read defensively, because
 * a baseline written by an older report may lack a field.
 */
export function diffSnapshots(previous = {}, current = {}) {
  const paths = (snapshot) => new Set((snapshot.catalogue ?? []).map((row) => row.path));
  const before = paths(previous);
  const after = paths(current);
  const beforeMessages = new Set(messages(previous));
  const afterMessages = new Set(messages(current));
  return {
    assets: count(current.stats?.assets) - count(previous.stats?.assets),
    problems: count(current.findings?.problems) - count(previous.findings?.problems),
    warnings: count(current.findings?.warnings) - count(previous.findings?.warnings),
    notes: count(current.findings?.notes) - count(previous.findings?.notes),
    evals: (current.evals ?? []).length - (previous.evals ?? []).length,
    evalTasks: count(current.evalTasks) - count(previous.evalTasks),
    unaccounted: coverageOf(current).none - coverageOf(previous).none,
    newAssets: [...after].filter((assetPath) => !before.has(assetPath)).sort(),
    removedAssets: [...before].filter((assetPath) => !after.has(assetPath)).sort(),
    newFindings: [...afterMessages].filter((message) => !beforeMessages.has(message)),
    resolvedFindings: [...beforeMessages].filter((message) => !afterMessages.has(message)),
  };
}
