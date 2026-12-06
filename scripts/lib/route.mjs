// Routing evals: given only the catalogue, does a prompt reach the asset meant for it?
//
// A harness decides whether to load a skill from its description alone, so a description
// that fails to attract its own prompts is the likeliest way an asset silently never runs.
// A case is one line, `- <prompt> -> skills/<name>`; this module parses them, builds the
// single question a model is asked, reads its answer, and scores both routers (the offline
// lexical one and a model) the same way.

import fs from "node:fs";
import path from "node:path";
import { root } from "./workspace.mjs";
import { exists } from "./catalog.mjs";
import { rank } from "./search.mjs";

export const DIR = path.join(root, "evals", "routes");

const CASE = /^-\s+(.+?)\s+->\s+((skills|agents)\/[a-z0-9][a-z0-9-]*)\s*$/;

/** Cases from one file's text: [{ prompt, expected }] plus the lines that did not parse. */
export function parseCases(text) {
  const cases = [];
  const bad = [];
  for (const [index, line] of String(text).split(/\r?\n/).entries()) {
    if (!line.startsWith("- ")) continue;
    const match = CASE.exec(line);
    if (match) cases.push({ prompt: match[1], expected: match[2] });
    else bad.push({ line: index + 1, text: line });
  }
  return { cases, bad };
}

/** Every case in evals/routes/*.md, each tagged with its file. */
export function load(dir = DIR) {
  if (!fs.existsSync(dir)) return { cases: [], problems: [] };
  const cases = [];
  const problems = [];
  for (const file of fs.readdirSync(dir).filter((entry) => entry.endsWith(".md")).sort()) {
    const parsed = parseCases(fs.readFileSync(path.join(dir, file), "utf8"));
    for (const entry of parsed.bad) problems.push(`evals/routes/${file}:${entry.line}: not a case — "- <prompt> -> skills/<name>"`);
    for (const entry of parsed.cases) {
      const [type, name] = entry.expected.split("/");
      if (!exists(type === "skills" ? "skill" : "agent", name)) {
        problems.push(`evals/routes/${file}: "${entry.prompt}" expects ${entry.expected}, which does not exist`);
      }
      cases.push({ ...entry, file: `evals/routes/${file}` });
    }
  }
  return { cases, problems };
}

/** The offline router: rank the catalogue against the prompt and take the best row. */
export function lexicalRoute(prompt, rows) {
  return rank(prompt, rows, { limit: 1 })[0]?.path ?? null;
}

/** One question covering every case, so a model run is one call instead of one per prompt. */
export function buildPrompt(rows, cases) {
  const catalogue = rows.map((row) => `- ${row.path}: ${row.description}`).join("\n");
  const requests = cases.map((entry, index) => `${index + 1}. ${entry.prompt}`).join("\n");
  return [
    "You route requests to assets. Below is a catalogue; for each numbered request, choose the single",
    "asset whose description best fits it, or `none` if no asset fits. Answer with one line per request,",
    "exactly `<number>: <asset path or none>`, and nothing else.",
    "",
    "Catalogue:",
    catalogue,
    "",
    "Requests:",
    requests,
  ].join("\n");
}

/** Read `N: path` lines back into an array aligned with the cases (null when unanswered). */
export function parseAnswers(text, count, paths) {
  const known = new Set(paths);
  const answers = Array.from({ length: count }, () => null);
  for (const line of String(text).split(/\r?\n/)) {
    const match = /^\s*(\d+)\s*[:.)-]\s*`?([a-z0-9/-]+)`?/i.exec(line);
    if (!match) continue;
    const index = Number(match[1]) - 1;
    if (index < 0 || index >= count) continue;
    const choice = match[2].toLowerCase();
    answers[index] = known.has(choice) ? choice : choice === "none" ? "none" : null;
  }
  return answers;
}

/** Right and wrong per case, and the share right. `chosen` aligns with `cases`. */
export function score(cases, chosen) {
  const results = cases.map((entry, index) => ({
    prompt: entry.prompt,
    expected: entry.expected,
    chosen: chosen[index] ?? null,
    ok: chosen[index] === entry.expected,
  }));
  const right = results.filter((entry) => entry.ok).length;
  return { results, right, total: results.length, accuracy: results.length ? right / results.length : 0 };
}

/** Which expected assets attract wrong answers: the pairs a description change should split. */
export function confusions(results) {
  const counts = new Map();
  for (const entry of results) {
    if (entry.ok || !entry.chosen) continue;
    const key = `${entry.expected} -> ${entry.chosen}`;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return [...counts.entries()].map(([pair, count]) => ({ pair, count })).sort((a, b) => b.count - a.count);
}
