// What the catalogue costs to carry: the context every linked asset spends on every turn.
//
// A harness loads each linked skill's name and description whether or not it is ever
// used, so the descriptions are a standing cost. This measures it, per profile, and finds
// pairs of descriptions close enough that a harness could not tell them apart.

import { assets } from "./catalog.mjs";
import * as catalogueIndex from "./index.mjs";
import { available, load, select } from "./profiles.mjs";
import { tokenSet, jaccard, estimateTokens } from "./text.mjs";

// The harness shows `name` and `description` per skill; the rest of SKILL.md loads only
// when the skill is chosen, so only these two fields count as the standing cost.
const cost = (asset) => estimateTokens(`${asset.name}: ${asset.description}`);

/** One entry per skill and agent: { path, type, name, tokens, status, description }. */
export function measure() {
  return assets()
    .filter((asset) => asset.type === "skill" || asset.type === "agent")
    .map((asset) => ({
      ...asset,
      tokens: cost(asset),
      status: catalogueIndex.statusFor(asset.path) ?? "active",
    }));
}

/** The assets a profile loads, or everything when no profile is named. */
export function forProfile(all, profileName) {
  if (!profileName) return all;
  const profile = load(profileName);
  const chosen = new Set([
    ...select(profile, "skill").map((name) => `skill:${name}`),
    ...select(profile, "agent").map((name) => `agent:${name}`),
  ]);
  return all.filter((asset) => chosen.has(`${asset.type}:${asset.name}`));
}

/** What a harness would carry: deprecated assets are not linked, so they are free. */
export const carried = (list) => list.filter((asset) => asset.status !== "deprecated");

export const total = (list) => list.reduce((sum, asset) => sum + asset.tokens, 0);

/** Every profile's total, so the page can compare "all" with a narrower one. */
export function byProfile(all) {
  return available().map((name) => {
    const list = carried(forProfile(all, name));
    return { profile: name, assets: list.length, tokens: total(list) };
  });
}

/**
 * Pairs of descriptions that overlap by at least `threshold` (Jaccard, 0..1), closest
 * first. Two assets a harness cannot tell apart will be chosen between at random.
 */
export function collisions(list, threshold = 0.5) {
  const prepared = list.map((asset) => ({ asset, set: tokenSet(asset.description) }));
  const pairs = [];
  for (let i = 0; i < prepared.length; i += 1) {
    for (let j = i + 1; j < prepared.length; j += 1) {
      const similarity = jaccard(prepared[i].set, prepared[j].set);
      if (similarity >= threshold) {
        pairs.push({ a: prepared[i].asset.path, b: prepared[j].asset.path, similarity: Number(similarity.toFixed(2)) });
      }
    }
  }
  return pairs.sort((x, y) => y.similarity - x.similarity);
}
