// INDEX.md as data, not as a string to search.
//
// Coverage used to be `index.includes(assetPath)`, which passes for `skills/search`
// when only `skills/search-plus` is listed. Parsing rows makes the check exact, and
// gives the rest of the workspace (new, librarian, a future list command) something
// to read instead of a Markdown table to grep.

import fs from "node:fs";
import path from "node:path";
import { root } from "./workspace.mjs";

export const INDEX_FILE = path.join(root, "INDEX.md");
const FALLBACK = [
  "| Type | Name | Path | What it's for | Harnesses | Status |",
  "| --- | --- | --- | --- | --- | --- |",
];

// An asset that earns its context is active; one being tried is trial; one on the way
// out is deprecated. Without a state, retiring meant deleting, and the 111 assets no
// transcript mentions had only "delete" as an answer.
export const STATUSES = ["active", "trial", "deprecated"];

/** Split a table row on unescaped pipes; `\|` inside a description stays one cell. */
function cellsOf(line) {
  const body = line.trim().replace(/^\|/, "").replace(/\|$/, "");
  return body.split(/(?<!\\)\|/).map((cell) => cell.trim().replace(/\\\|/g, "|"));
}

/** Parse table rows; ignores the header, the separator and anything that is not a row. */
export function parse(text) {
  const rows = [];
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim().startsWith("|")) continue;
    const cells = cellsOf(line);
    if (cells.length < 3) continue;
    if (/^:?-{3,}:?$/.test(cells[0])) continue;
    if (cells[0] === "Type") continue;
    rows.push({
      type: cells[0],
      name: cells[1],
      path: cells[2],
      description: cells[3] ?? "",
      harnesses: cells[4] ?? "",
      // A row written before the column existed is active, not unclassifiable.
      status: cells[5] ?? "active",
    });
  }
  return rows;
}

function read(file) {
  return fs.existsSync(file) ? fs.readFileSync(file, "utf8") : "";
}

export function rows(file = INDEX_FILE) {
  return parse(read(file));
}

/** Exact path membership. `skills/search` is not covered by `skills/search-plus`. */
export function hasPath(assetPath, file = INDEX_FILE) {
  return rows(file).some((row) => row.path === assetPath);
}

/** Assets ({path} or plain paths) that the catalogue does not list yet. */
export function missing(assets, file = INDEX_FILE) {
  const known = new Set(rows(file).map((row) => row.path));
  return assets
    .map((asset) => (typeof asset === "string" ? asset : asset.path))
    .filter((assetPath) => assetPath && !known.has(assetPath));
}

/**
 * Harness names a row claims, or null when it claims none (any harness).
 *
 * The Harnesses column was decorative: `INDEX.md` said a skill was `claude`-only while
 * `link.mjs --target codex` linked it anyway. Reading the cell here is what lets linking
 * and doctor honour it, and check.mjs reject a name that is not a harness at all.
 */
export function harnessesFor(assetPath, file = INDEX_FILE) {
  const row = rows(file).find((entry) => entry.path === assetPath);
  if (!row) return null;
  const cell = row.harnesses.trim();
  if (!cell || cell === "—" || cell === "-") return null;
  return cell
    .split(",")
    .map((name) => name.trim().toLowerCase())
    .filter(Boolean);
}

/** The Status cell for this asset, or null when the catalogue has no such row. */
export function statusFor(assetPath, file = INDEX_FILE) {
  const row = rows(file).find((entry) => entry.path === assetPath);
  return row ? row.status : null;
}

/**
 * Change one row's Status in place. Returns true when the file changed, false when the
 * row is missing or already has that status; an unknown status is an error, not a no-op.
 */
export function setStatus(assetPath, status, file = INDEX_FILE) {
  if (!STATUSES.includes(status)) throw new Error(`unknown status "${status}" — expected ${STATUSES.join(", ")}`);
  const current = rows(file);
  const row = current.find((entry) => entry.path === assetPath);
  if (!row || row.status === status) return false;
  row.status = status;
  fs.writeFileSync(file, render(read(file), current));
  return true;
}

/** Whether one harness should link or check this asset (uncatalogued means anywhere). */
export function supports(targetName, assetPath, file = INDEX_FILE) {
  const claimed = harnessesFor(assetPath, file);
  return claimed === null || claimed.includes(targetName);
}

const COLUMNS = ["type", "name", "path", "description", "harnesses", "status"];

const LABELS = ["Type", "Name", "Path", "What it's for", "Harnesses", "Status"];

// A cell is one line: a newline would break the row, and a raw pipe would split it.
const escapeCell = (value) => String(value ?? "").replace(/\r?\n/g, " ").replace(/\|/g, "\\|");

/** The six cells of a row as the file writes them. */
function cells(row) {
  return COLUMNS.map((key) => escapeCell(row[key]));
}

/** One row, padded to `columnWidths` so the table keeps its shape. */
function formatRow(row, columnWidths) {
  const padded = cells(row).map((cell, index) => cell.padEnd(Math.max(columnWidths[index] ?? 0, cell.length)));
  return `| ${padded.join(" | ")} |`;
}

/** The header and separator, regenerated at `columnWidths`. */
function heading(headerLine, columnWidths) {
  // A table written before the Status column existed still has to come out with every
  // column, so a missing label falls back to its name rather than shifting the row.
  const written = headerLine.split("|").slice(1, -1).map((cell) => cell.trim());
  const labels = COLUMNS.map((key, index) => written[index] || LABELS[index] || key);
  const header = labels.slice(0, columnWidths.length).map((label, index) => label.padEnd(columnWidths[index])).join(" | ");
  const dashes = columnWidths.map((width) => "-".repeat(width)).join(" | ");
  return [`| ${header} |`, `| ${dashes} |`];
}

/**
 * Rewrite the table block in place: same order, new rows appended, every row padded to
 * one set of widths. Text outside the table is left alone.
 */
export function render(text, rows) {
  const lines = text.split(/\r?\n/);
  const start = lines.findIndex((line) => line.trim().startsWith("|"));
  if (start === -1) {
    const widths = COLUMNS.map((key, index) => Math.max(key.length, ...rows.map((row) => cells(row)[index].length)));
    return [...heading(FALLBACK[0], widths), ...rows.map((row) => formatRow(row, widths)), ""].join("\n");
  }
  let end = start;
  while (end + 1 < lines.length && lines[end + 1].trim().startsWith("|")) end += 1;

  const widths = COLUMNS.map((key, index) =>
    Math.max(
      sizesFrom(lines[start + 1])[index] ?? key.length,
      key.length,
      ...rows.map((row) => cells(row)[index].length),
    ),
  );
  const block = [...heading(lines[start], widths), ...rows.map((row) => formatRow(row, widths))];
  return [...lines.slice(0, start), ...block, ...lines.slice(end + 1)].join("\n");
}

function sizesFrom(separatorLine) {
  if (!separatorLine) return [];
  return separatorLine.split("|").slice(1, -1).map((cell) => cell.trim().replace(/:/g, "").length);
}

/** Append one row, skipping a path that is already catalogued. Returns rows written. */
export function appendRow(
  { type, name, path: assetPath, description, harnesses = "claude", status = "active" },
  file = INDEX_FILE,
) {
  if (hasPath(assetPath, file)) return 0;
  const current = read(file) || `${FALLBACK.join("\n")}\n`;
  const row = {
    type,
    name,
    path: assetPath,
    description: description ?? "TODO: one sentence on what this is and when to use it.",
    harnesses,
    status,
  };
  // `render` re-pads the whole table, so the new row lines up with the old ones.
  fs.writeFileSync(file, render(current, [...rows(file), row]));
  return 1;
}
