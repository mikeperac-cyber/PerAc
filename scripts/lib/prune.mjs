// A keep / narrow / deprecate scorecard per asset, from the three kinds of evidence the
// repo already collects: recorded use, an eval result, and whether a profile selects it.
//
// Each of those answered one question on its own (`usage --unused`, `evals`, `check`).
// The decision needs them together: an asset nobody loads *and* nobody ever tested is a
// different case from one that passed its eval and still never runs — the second has a
// routing problem, not a content problem.

import { names, pathOf } from "./catalog.mjs";
import * as catalogueIndex from "./index.mjs";
import * as evidence from "./evidence.mjs";
import { available, load } from "./profiles.mjs";

/**
 * Decide one asset. `recent` means a recorded use inside the window (or any use when no
 * window was asked for). Returns { verdict, reason }.
 *
 *   keep       in use
 *   promote    a trial asset that is in use
 *   narrow     passed an eval but is never loaded: fix its description, not its content
 *   unlink     unused and untested, but a profile still selects it: remove it there first
 *   deprecate  unused, untested, selected by nothing
 *   retired    already deprecated and, rightly, unused
 *   revive     deprecated but in use: the status is wrong
 */
export function verdict({ status, recent, hasResult, profiles }) {
  if (status === "deprecated") {
    return recent
      ? { verdict: "revive", reason: "deprecated, but the logs record it being loaded" }
      : { verdict: "retired", reason: "deprecated and unused" };
  }
  if (recent) {
    return status === "trial"
      ? { verdict: "promote", reason: "a trial asset that is being loaded" }
      : { verdict: "keep", reason: "recorded as loaded" };
  }
  if (hasResult) return { verdict: "narrow", reason: "it passed an eval but is never loaded — its description is not routing to it" };
  if (profiles.length) {
    return { verdict: "unlink", reason: `unused and untested, but selected by profile ${profiles.join(", ")} — remove it there first` };
  }
  return { verdict: "deprecate", reason: "no recorded use, no eval result, selected by no profile" };
}

/** The profiles that name this asset explicitly ("*" selects everything, so it says nothing). */
export function profilesNaming(type, name) {
  const key = { skill: "skills", agent: "agents" }[type];
  return available().filter((profile) => {
    const listed = load(profile)?.[key];
    return Array.isArray(listed) && listed.includes(name);
  });
}

/**
 * Score every skill and agent. `usage` is the `scan().rows` array; `staleDays` of 0 means
 * any recorded use counts, otherwise the last use must fall inside the window.
 */
export function scorecard(usage, { staleDays = 0, now = Date.now() } = {}) {
  const byKey = new Map(usage.map((row) => [`${row.type}:${row.name}`, row]));
  const cutoff = staleDays > 0 ? now - staleDays * 86_400_000 : 0;
  const cards = [];
  for (const type of ["skill", "agent"]) {
    for (const name of names(type)) {
      const assetPath = pathOf(type, name);
      const row = byKey.get(`${type}:${name}`);
      // A hit with no timestamp cannot be dated, so it is not evidence of being stale.
      const recent = Boolean(row) && (cutoff === 0 || row.last === 0 || row.last >= cutoff);
      const status = catalogueIndex.statusFor(assetPath) ?? "active";
      const profiles = profilesNaming(type, name);
      cards.push({
        path: assetPath,
        type,
        name,
        status,
        hits: row?.count ?? 0,
        last: row?.last || null,
        hasResult: evidence.has(type, name),
        profiles,
        ...verdict({ status, recent, hasResult: evidence.has(type, name), profiles }),
      });
    }
  }
  return cards;
}

/** The status each verdict implies, for the verdicts `--apply` is allowed to act on. */
export const ACTIONS = { deprecate: "deprecated", promote: "active" };
