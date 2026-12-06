// Small text measures shared by the commands that compare descriptions with prompts.
//
// route, budget, suggest and find all ask "how much do these two pieces of text have in
// common"; one tokenizer keeps their answers consistent with each other.

const STOP = new Set(
  (
    "the a an and or but if then than that this these those with without into onto from for of to in on at by as is are was were be been being it its " +
    "use used using when whenever before after while where which who whom what how why not no yes can could should would will may might must do does did " +
    "you your we our they their them i me my one two more most some any all each every about over under again also just only very too so such via per " +
    "needs need want wants work works working task tasks thing things like make makes made get gets got new"
  ).split(" "),
);

/** Lowercase word tokens of length 3+, minus stop words, with a plural folded away. */
export function tokens(text) {
  const found = String(text ?? "")
    .toLowerCase()
    .match(/[a-z0-9][a-z0-9-]*/g);
  if (!found) return [];
  const out = [];
  for (let word of found) {
    // "reviews" and "review" are one idea; a deliberately crude stem keeps this dependency-free.
    if (word.length > 4 && word.endsWith("s") && !word.endsWith("ss")) word = word.slice(0, -1);
    if (word.length < 3 || STOP.has(word)) continue;
    out.push(word);
  }
  return out;
}

export const tokenSet = (text) => new Set(tokens(text));

/** Intersection over union of two token sets (0 when either is empty). */
export function jaccard(a, b) {
  if (a.size === 0 || b.size === 0) return 0;
  let shared = 0;
  for (const item of a) if (b.has(item)) shared += 1;
  return shared / (a.size + b.size - shared);
}

/** Shared tokens over the smaller set: "how much of the shorter text is covered". */
export function coverage(a, b) {
  if (a.size === 0 || b.size === 0) return 0;
  let shared = 0;
  for (const item of a) if (b.has(item)) shared += 1;
  return shared / Math.min(a.size, b.size);
}

/**
 * "90", "30d", "12w", "6m" or "1y" as a number of days, or null when it is none of those.
 * A bare number is days; a month is 30 days and a year 365, which is as exact as a
 * "has this been used lately" question needs.
 */
export function parseDuration(value) {
  const match = /^(\d+)\s*([dwmy]?)$/.exec(String(value).trim());
  if (!match) return null;
  return Number(match[1]) * { d: 1, w: 7, m: 30, y: 365 }[match[2] || "d"];
}

/** A rough token count for budgeting: about four characters to a token. */
export const estimateTokens = (text) => Math.ceil(String(text ?? "").length / 4);
