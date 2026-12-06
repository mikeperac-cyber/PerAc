// Ranking assets against a free-text query.
//
// `find` prints the ranking, `route` uses it as its offline router, `suggest` asks whether
// a recurring prompt is already covered, and the MCP server returns it to an agent. One
// scorer keeps all four from disagreeing about what "matches" means.

import { tokenSet, tokens } from "./text.mjs";

/**
 * Rank rows ({ path, name, description, ... }) against `query`, best first.
 *
 * The score is the share of the query's tokens the row explains, with a name hit worth
 * more than a description hit: a prompt that says "release notes" should reach
 * `skills/release-notes` even when its description phrases the idea differently.
 * Rows that explain nothing are dropped.
 */
export function rank(query, rows, { limit = Infinity } = {}) {
  const wanted = [...new Set(tokens(query))];
  if (wanted.length === 0) return [];
  const scored = [];
  for (const row of rows) {
    const name = tokenSet(String(row.name ?? "").replace(/-/g, " "));
    const description = tokenSet(row.description);
    let score = 0;
    for (const word of wanted) {
      if (name.has(word)) score += 2;
      else if (description.has(word)) score += 1;
    }
    if (score > 0) scored.push({ ...row, score: score / (wanted.length * 2) });
  }
  scored.sort((a, b) => b.score - a.score || a.path.localeCompare(b.path));
  return scored.slice(0, limit);
}
