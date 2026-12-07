// The workspace as one document: a pure function from a snapshot to HTML.
//
// Nothing here reads a file: `snapshot()` gathers, `render()` draws, so the page can be
// written by `report` and served by `serve` from the same function with no drift.
//
// The server renders every row; the inline script only toggles `hidden` on those rows,
// updates a count and points `aria-sort` at the chosen column. It never builds markup and
// never fetches, so the page works from disk with JavaScript off.

export function escapeHtml(value) {
  return String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

const LAYOUTS = new Set(["signal", "editorial"]);

const STYLES = `
:root {
  color-scheme: dark;
  --bg: #0b0e14;
  --surface: #121722;
  --surface-2: #171e2b;
  --text: #e6edf7;
  --muted: #8a97ab;
  --border: #222b3b;
  --accent: #f0b429;
  --problem: #f47067;
  --warning: #d9a24a;
  --note: #6cb6ff;
  --ok: #6fd08c;
  --radius: 14px;
  --shadow: 0 1px 0 rgba(255, 255, 255, 0.03), 0 12px 32px -18px rgba(0, 0, 0, 0.9);
}
* { box-sizing: border-box; }
html { background: var(--bg); }
body {
  margin: 0 auto;
  max-width: 1160px;
  padding: 40px 24px 80px;
  color: var(--text);
  font: 15px/1.55 "ui-sans-serif", "Segoe UI", system-ui, -apple-system, sans-serif;
  -webkit-font-smoothing: antialiased;
}
a { color: var(--accent); }
h1, h2, h3 { margin: 0; letter-spacing: -0.01em; }
.masthead { display: flex; flex-wrap: wrap; align-items: flex-end; gap: 16px 32px; justify-content: space-between; }
.eyebrow { margin: 0 0 6px; color: var(--muted); font-size: 12px; letter-spacing: 0.16em; text-transform: uppercase; }
.masthead h1 { font-size: clamp(28px, 4vw, 40px); font-weight: 650; }
.masthead .meta { margin: 0; color: var(--muted); font-size: 13px; }
.scan-note { margin: 14px 0 0; color: var(--muted); font-size: 12px; }
.stats { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 12px; margin: 28px 0 36px; }
.stat { background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius); padding: 18px 20px; box-shadow: var(--shadow); }
.stat .value { display: block; font-size: 30px; font-weight: 650; line-height: 1.1; font-variant-numeric: tabular-nums; }
.stat .label { display: block; margin-top: 4px; color: var(--muted); font-size: 12px; letter-spacing: 0.08em; text-transform: uppercase; }
.stat.is-problem .value { color: var(--problem); }
.panels { display: grid; grid-template-columns: minmax(0, 1.1fr) minmax(0, 0.9fr); gap: 20px; align-items: start; }
.panels > section.card:only-child { grid-column: 1 / -1; }
section.card { background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius); padding: 22px 24px; box-shadow: var(--shadow); }
section.card + section.card { margin-top: 20px; }
.panels > section.card + section.card { margin-top: 0; }
.card h2 { display: flex; align-items: baseline; gap: 10px; font-size: 15px; letter-spacing: 0.1em; text-transform: uppercase; color: var(--muted); font-weight: 600; }
.summary { margin: 4px 0 16px; color: var(--muted); font-size: 13px; }
.findings { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
.findings li { border: 1px solid var(--border); border-left-width: 3px; border-radius: 10px; background: var(--surface-2); padding: 11px 14px; font-size: 14px; overflow-wrap: anywhere; }
.findings li.problem { border-left-color: var(--problem); }
.findings li.warning { border-left-color: var(--warning); }
.findings li.note { border-left-color: var(--note); }
.rule { display: inline-block; margin-right: 8px; padding: 1px 7px; border: 1px solid var(--border); border-radius: 999px; color: var(--muted); font-size: 11px; letter-spacing: 0.04em; white-space: nowrap; }
.jump { margin-left: 8px; text-decoration: none; font-weight: 650; }
.empty { margin: 0; padding: 14px 16px; border: 1px dashed var(--border); border-radius: 10px; color: var(--muted); font-size: 14px; }
.empty.ok { border-color: rgba(111, 208, 140, 0.35); color: var(--ok); }
.chain { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
.chain li { display: grid; grid-template-columns: auto minmax(0, 1fr); align-items: center; gap: 10px; font-size: 14px; }
.chain .marker { width: 22px; height: 22px; border-radius: 50%; border: 1px solid var(--border); display: grid; place-items: center; color: var(--muted); font-size: 11px; font-variant-numeric: tabular-nums; }
.chain .skill { font-family: "ui-monospace", "SFMono-Regular", "Consolas", monospace; font-size: 13px; overflow-wrap: anywhere; }
.chain .next { color: var(--muted); font-size: 12px; }
.chain li.is-end .marker { border-color: rgba(111, 208, 140, 0.5); color: var(--ok); }
.broken { margin: 14px 0 0; padding: 0; list-style: none; display: grid; gap: 6px; }
.broken li { color: var(--problem); font-size: 13px; overflow-wrap: anywhere; }
.resolved { margin: 6px 0 0; padding: 0; list-style: none; display: grid; gap: 6px; }
.resolved li { color: var(--ok); font-size: 13px; overflow-wrap: anywhere; }
.since-list { list-style: none; margin: 0 0 14px; padding: 0; display: grid; gap: 4px; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); font-size: 13px; }
.since-list .delta { display: inline-block; min-width: 2.4em; font-weight: 650; font-variant-numeric: tabular-nums; }
.since-list .is-up { color: var(--warning); }
.since-list .is-down { color: var(--ok); }
.budget, .stale, .links { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; font-size: 13px; }
.budget li, .stale li, .links li { display: flex; flex-wrap: wrap; align-items: baseline; gap: 8px; }
.budget .path, .stale .path, .links .path { font-family: "ui-monospace", "SFMono-Regular", "Consolas", monospace; font-size: 12px; overflow-wrap: anywhere; }
.budget .cost { margin-left: auto; color: var(--muted); font-variant-numeric: tabular-nums; }
.pairs { margin: 8px 0 0; padding: 0; list-style: none; display: grid; gap: 4px; font-size: 12px; color: var(--warning); overflow-wrap: anywhere; }
.evals { width: 100%; border-collapse: collapse; font-size: 13px; }
.evals th, .evals td { text-align: left; padding: 8px 10px; border-bottom: 1px solid var(--border); vertical-align: top; }
.evals th { color: var(--muted); font-weight: 600; font-size: 11px; letter-spacing: 0.08em; text-transform: uppercase; }
.evals td { font-family: "ui-monospace", "SFMono-Regular", "Consolas", monospace; font-size: 12px; }
.evals tr:last-child td { border-bottom: 0; }
.toolbar { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; margin: 4px 0 14px; }
.toolbar input, .toolbar select {
  appearance: none;
  background: var(--surface-2);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 9px;
  padding: 8px 11px;
  font: inherit;
  font-size: 13px;
}
.toolbar input { flex: 1 1 220px; min-width: 0; }
.toolbar input:focus-visible, .toolbar select:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
.count { margin: 0 0 0 auto; color: var(--muted); font-size: 12px; font-variant-numeric: tabular-nums; }
.table-wrap { overflow-x: auto; border: 1px solid var(--border); border-radius: 12px; }
table.catalogue { width: 100%; border-collapse: collapse; font-size: 13px; }
.catalogue th { text-align: left; padding: 10px 14px; background: var(--surface-2); color: var(--muted); font-size: 11px; letter-spacing: 0.08em; text-transform: uppercase; font-weight: 600; white-space: nowrap; }
.catalogue td { padding: 11px 14px; border-top: 1px solid var(--border); vertical-align: top; }
.catalogue tbody tr:hover { background: rgba(255, 255, 255, 0.02); }
.catalogue tbody tr:target { background: rgba(240, 180, 41, 0.12); }
.catalogue .path { font-family: "ui-monospace", "SFMono-Regular", "Consolas", monospace; font-size: 12px; }
.catalogue .desc { color: var(--muted); min-width: 260px; }
.badge { display: inline-block; padding: 2px 8px; border-radius: 999px; border: 1px solid var(--border); background: var(--surface-2); color: var(--muted); font-size: 11px; letter-spacing: 0.04em; white-space: nowrap; }
.badge.active { color: var(--ok); border-color: rgba(111, 208, 140, 0.35); }
.badge.trial { color: var(--warning); border-color: rgba(217, 162, 74, 0.35); }
.badge.deprecated { color: var(--problem); border-color: rgba(244, 112, 103, 0.35); }
.dash { color: var(--muted); }
.footnote { margin-top: 28px; color: var(--muted); font-size: 12px; }
@media (max-width: 860px) {
  .panels { grid-template-columns: minmax(0, 1fr); }
}
@media (max-width: 720px) {
  body { padding: 28px 16px 60px; }
  .stats { grid-template-columns: repeat(2, minmax(0, 1fr)); }
}
@media print {
  :root {
    color-scheme: light;
    --bg: #ffffff;
    --surface: #ffffff;
    --surface-2: #f5f5f5;
    --text: #111111;
    --muted: #555555;
    --border: #cccccc;
    --accent: #5a3d00;
    --shadow: none;
  }
  body { max-width: none; padding: 0; }
  .toolbar, .footnote, .jump { display: none; }
  section.card, .stat { box-shadow: none; }
  section.card { break-inside: avoid; }
  .catalogue tbody tr { break-inside: avoid; }
}

/* Editorial: a light page. One headline, findings as a numbered ledger, pipeline as
   chips, eval coverage on one line, the same catalogue table. */
html.layout-editorial {
  color-scheme: light;
  --bg: #fbfaf7;
  --surface: #ffffff;
  --surface-2: #f4f1ea;
  --text: #1d1c19;
  --muted: #6f6a60;
  --border: #e4dfd4;
  --accent: #a2591c;
  --problem: #b3261e;
  --warning: #8a5a00;
  --note: #1f5d9c;
  --ok: #2f6b3f;
  --shadow: 0 1px 0 rgba(0, 0, 0, 0.02);
}
html.layout-editorial body { font: 16px/1.6 Georgia, "Iowan Old Style", "Times New Roman", serif; }
html.layout-editorial .eyebrow { letter-spacing: 0.22em; }
html.layout-editorial .masthead h1 { font-size: clamp(34px, 6vw, 54px); font-weight: 400; letter-spacing: -0.02em; }
html.layout-editorial .stats { gap: 0; border-top: 1px solid var(--border); border-bottom: 1px solid var(--border); margin: 22px 0 36px; }
html.layout-editorial .stat { background: none; border: 0; border-radius: 0; box-shadow: none; padding: 16px 18px 16px 0; }
html.layout-editorial .stat + .stat { border-left: 1px solid var(--border); padding-left: 18px; }
html.layout-editorial .stat .value { font-size: 26px; font-weight: 400; }
html.layout-editorial section.card { background: none; border: 0; border-radius: 0; box-shadow: none; padding: 0; }
html.layout-editorial section.card + section.card { margin-top: 40px; }
html.layout-editorial .panels > section.card + section.card { margin-top: 0; }
html.layout-editorial .panels { grid-template-columns: minmax(0, 1fr); }
html.layout-editorial .card h2 { font-family: "ui-sans-serif", "Segoe UI", system-ui, sans-serif; font-size: 12px; }
html.layout-editorial .findings { counter-reset: finding; gap: 0; }
html.layout-editorial .findings li { counter-increment: finding; background: none; border: 0; border-bottom: 1px solid var(--border); border-radius: 0; padding: 12px 0 12px 44px; position: relative; }
html.layout-editorial .findings li::before { content: counter(finding, decimal-leading-zero); position: absolute; left: 0; top: 13px; color: var(--muted); font-size: 12px; font-family: "ui-monospace", "Consolas", monospace; }
html.layout-editorial .findings li.problem { border-left: 0; }
html.layout-editorial .findings li.problem::before { color: var(--problem); }
html.layout-editorial .findings li.warning::before { color: var(--warning); }
html.layout-editorial .findings li.note::before { color: var(--note); }
html.layout-editorial .chain { display: flex; flex-wrap: wrap; gap: 8px; }
html.layout-editorial .chain li { display: inline-grid; grid-template-columns: auto auto; gap: 8px; border: 1px solid var(--border); border-radius: 999px; padding: 5px 12px 5px 6px; background: var(--surface-2); }
html.layout-editorial .chain .next { display: none; }
html.layout-editorial .table-wrap { border: 0; border-top: 1px solid var(--border); border-radius: 0; }
html.layout-editorial .catalogue th { background: none; border-bottom: 1px solid var(--border); }
html.layout-editorial .catalogue td { border-top: 0; border-bottom: 1px solid var(--border); }
html.layout-editorial .toolbar input, html.layout-editorial .toolbar select { border-radius: 0; border-width: 0 0 1px; background: none; }
`;

const FILTER_SCRIPT = `
(function () {
  var search = document.getElementById('filter-search');
  var type = document.getElementById('filter-type');
  var status = document.getElementById('filter-status');
  var sort = document.getElementById('filter-sort');
  var count = document.getElementById('filter-count');
  var body = document.querySelector('table.catalogue tbody');
  if (!search || !type || !status || !count || !body) return;
  var rows = Array.prototype.slice.call(body.querySelectorAll('tr.asset'));
  var total = rows.length;
  var headers = {
    name: document.getElementById('th-name'),
    type: document.getElementById('th-type')
  };

  function apply() {
    var query = search.value.trim().toLowerCase();
    var shown = 0;
    for (var i = 0; i < rows.length; i++) {
      var row = rows[i];
      var text = row.textContent.toLowerCase();
      var visible =
        (query === '' || text.indexOf(query) !== -1) &&
        (type.value === 'all' || row.getAttribute('data-type') === type.value) &&
        (status.value === 'all' || row.getAttribute('data-status') === status.value);
      row.hidden = !visible;
      if (visible) shown++;
    }
    count.textContent = shown + ' of ' + total + ' assets';
  }

  function keyOf(row) {
    var cell = row.querySelector('.path');
    return cell ? cell.textContent.toLowerCase() : '';
  }

  function order() {
    var mode = sort ? sort.value : 'name';
    rows.sort(function (a, b) {
      var left = (mode === 'type' ? (a.getAttribute('data-type') || '') + ' ' : '') + keyOf(a);
      var right = (mode === 'type' ? (b.getAttribute('data-type') || '') + ' ' : '') + keyOf(b);
      return left.localeCompare(right);
    });
    for (var i = 0; i < rows.length; i++) body.appendChild(rows[i]);
    for (var key in headers) {
      if (headers[key]) headers[key].setAttribute('aria-sort', key === mode ? 'ascending' : 'none');
    }
  }

  function hasOption(select, value) {
    for (var i = 0; i < select.options.length; i++) {
      if (select.options[i].value === value) return true;
    }
    return false;
  }

  var params = new URLSearchParams(location.search);
  var initial = params.get('q');
  if (initial) search.value = initial;
  var initialType = params.get('type');
  if (initialType && hasOption(type, initialType)) type.value = initialType;
  var initialStatus = params.get('status');
  if (initialStatus && hasOption(status, initialStatus)) status.value = initialStatus;

  search.addEventListener('input', apply);
  type.addEventListener('change', apply);
  status.addEventListener('change', apply);
  if (sort) sort.addEventListener('change', function () { order(); apply(); });

  // "/" focuses the search from anywhere on the page, the way search boxes usually work.
  document.addEventListener('keydown', function (event) {
    if (event.key !== '/' || event.ctrlKey || event.metaKey || event.altKey) return;
    var tag = (event.target && event.target.tagName) || '';
    if (tag === 'INPUT' || tag === 'SELECT' || tag === 'TEXTAREA') return;
    event.preventDefault();
    search.focus();
  });

  order();
  apply();
})();
`;

const SEVERITY_ORDER = { problem: 0, warning: 1, note: 2 };

// Findings arrive once, from `checks.review()`: each carries the rule that produced it.
// Problems first; within a rank, one rule's findings sit together (a rule that fires
// eight times is one thing to fix). The sort is stable, so a rule's own order is kept.
const rankedFindings = (findings) => {
  const source = Array.isArray(findings.details)
    ? findings.details
    : [
        ...(findings.problems ?? []).map((message) => ({ rule: "", severity: "problem", message })),
        ...(findings.warnings ?? []).map((message) => ({ rule: "", severity: "warning", message })),
        ...(findings.notes ?? []).map((message) => ({ rule: "", severity: "note", message })),
      ];
  return [...source].sort(
    (a, b) =>
      (SEVERITY_ORDER[a.severity] ?? 3) - (SEVERITY_ORDER[b.severity] ?? 3) ||
      String(a.rule ?? "").localeCompare(String(b.rule ?? "")),
  );
};

const anchorOf = (row) => `asset-${row.type}-${row.name}`;

const escapeRegExp = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

// A finding names a path; point it at that catalogue row when there is one. The section
// sorts longest-first once, so `skills/a` cannot shadow `skills/a-longer`.
const rowFor = (message, rows) => rows.find((row) => new RegExp(`${escapeRegExp(row.path)}(?![a-z0-9-])`).test(message)) ?? null;

const findingsSection = (findings, catalogue = []) => {
  const { problems, warnings, notes } = findings;
  const ranked = rankedFindings(findings);
  const rows = [...catalogue].sort((a, b) => b.path.length - a.path.length);
  const counts = new Map();
  for (const item of ranked) {
    if (!item.rule) continue;
    const key = `${item.severity}:${item.rule}`;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return `
    <section class="card">
      <h2>Needs attention</h2>
      <p class="summary">${problems.length} problems, ${warnings.length} warnings, ${notes.length} notes</p>
      ${
        ranked.length === 0
          ? `<p class="empty ok">No problems — every asset validates.</p>`
          : `<ul class="findings">${ranked
              .map((item) => {
                const tally = item.rule ? counts.get(`${item.severity}:${item.rule}`) : 0;
                const badge = item.rule
                  ? `<span class="rule">${escapeHtml(item.rule)}${tally > 1 ? ` ×${tally}` : ""}</span>`
                  : "";
                const row = rowFor(item.message, rows);
                const jump = row
                  ? ` <a class="jump" href="#${escapeHtml(anchorOf(row))}" aria-label="Show ${escapeHtml(row.path)} in the catalogue">↓</a>`
                  : "";
                return `<li class="${escapeHtml(item.severity)}">${badge}${escapeHtml(item.message)}${jump}</li>`;
              })
              .join("")}</ul>`
      }
    </section>`;
};

const pipelineSection = (pipeline) => {
  const { steps, end, stranded, problems } = pipeline;
  return `
    <section class="card">
      <h2>Pipeline</h2>
      <p class="summary">${end ? `Ends at ${escapeHtml(end)}` : "No single end"}</p>
      ${
        steps.length === 0
          ? `<p class="empty">No chain found${stranded.length ? ` — stranded: ${stranded.map(escapeHtml).join(", ")}` : ""}</p>`
          : `<ol class="chain">${steps
              .map((step, position) => {
                const last = step.next === null;
                return `<li${last ? ' class="is-end"' : ""}><span class="marker">${position + 1}</span><span><span class="skill">${escapeHtml(step.skill)}</span>${
                  last ? '<span class="next"> — the end of the chain</span>' : `<span class="next"> → ${escapeHtml(step.next)}</span>`
                }</span></li>`;
              })
              .join("")}</ol>`
      }
      ${
        problems.length
          ? `<ul class="broken">${problems.map((text) => `<li>${escapeHtml(text)}</li>`).join("")}</ul>`
          : ""
      }
      ${
        stranded.length
          ? `<p class="summary">Stranded: ${stranded.map((assetPath) => `<span class="badge deprecated">${escapeHtml(assetPath)}</span>`).join(" ")}</p>`
          : ""
      }
    </section>`;
};

const coverageLine = (coverage) => {
  const tally = { result: 0, task: 0, waiver: 0, none: 0 };
  for (const item of coverage) tally[item.state] = (tally[item.state] ?? 0) + 1;
  return `${tally.result} with a recorded result, ${tally.task} with a task, ${tally.waiver} waived with "evals: none", ${tally.none} unaccounted`;
};

const evalsSection = (evals, evalTasks, unrecorded, coverage = [], evidenceStale = null) => `
    <section class="card">
      <h2>Eval coverage</h2>
      <p class="summary">${evals.length} recorded result${evals.length === 1 ? "" : "s"} of ${evalTasks} task${evalTasks === 1 ? "" : "s"}</p>
      ${coverage.length ? `<p class="summary">Assets with evidence: ${coverageLine(coverage)}.</p>` : ""}
      ${
        evidenceStale?.rows?.length
          ? `<p class="summary">Evidence older than ${evidenceStale.days} day${evidenceStale.days === 1 ? "" : "s"}: ${evidenceStale.rows
              .map((row) => `${escapeHtml(row.path)} (last ${escapeHtml(row.last)})`)
              .join(", ")}</p>`
          : ""
      }
      ${
        unrecorded.length
          ? `<p class="summary">Awaiting a first result: ${unrecorded.map(escapeHtml).join(", ")}</p>`
          : ""
      }
      ${
        evals.length === 0
          ? `<p class="empty">No eval results recorded.</p>`
          : `<div class="table-wrap"><table class="evals">
        <thead><tr><th>Task</th><th>Asset</th><th>Recorded</th><th>Model</th><th>Harness</th></tr></thead>
        <tbody>${evals
          .map(
            (entry) =>
              `<tr><td>${escapeHtml(entry.task)}</td><td>${escapeHtml(entry.asset)}</td><td>${escapeHtml(entry.recorded)}</td><td>${escapeHtml(entry.model)}</td><td>${escapeHtml(entry.harness)}</td></tr>`,
          )
          .join("")}</tbody>
      </table></div>`
      }
    </section>`;

const budgetSection = (budget) => {
  if (!budget) return "";
  const { tokens, assets, top = [], collisions = [] } = budget;
  return `
    <section class="card">
      <h2>Context budget</h2>
      <p class="summary">${assets} skills and agents carry about ${tokens} tokens of description on every turn.</p>
      ${
        top.length
          ? `<ul class="budget">${top
              .map((asset) => `<li><span class="path">${escapeHtml(asset.path)}</span><span class="cost">${asset.tokens}</span></li>`)
              .join("")}</ul>`
          : ""
      }
      ${
        collisions.length
          ? `<p class="summary">${collisions.length} pair${collisions.length === 1 ? "" : "s"} of descriptions a harness could not tell apart:</p><ul class="pairs">${collisions
              .map((pair) => `<li>${pair.similarity.toFixed(2)} ${escapeHtml(pair.a)} ~ ${escapeHtml(pair.b)}</li>`)
              .join("")}</ul>`
          : `<p class="summary">No two descriptions overlap by 0.5 or more.</p>`
      }
    </section>`;
};

const staleSection = (stale) => {
  if (!stale) return "";
  const { days, rows } = stale;
  return `
    <section class="card">
      <h2>Dead weight</h2>
      <p class="summary">${rows.length} active asset${rows.length === 1 ? "" : "s"} with no recorded use in ${days} day${days === 1 ? "" : "s"}.</p>
      ${
        rows.length === 0
          ? `<p class="empty ok">Every active asset was used inside the window.</p>`
          : `<ul class="stale">${rows
              .map(
                (row) =>
                  `<li><span class="path">${escapeHtml(row.path)}</span><span class="badge">${
                    row.last ? `last ${escapeHtml(row.last)}` : "never"
                  }</span><span class="dash">${row.count} hit${row.count === 1 ? "" : "s"}</span></li>`,
              )
              .join("")}</ul>`
      }
    </section>`;
};

// Count, state, and the badge tone that state deserves.
const LINK_KINDS = [
  ["linked", "active"],
  ["missing", ""],
  ["dangling", "deprecated"],
  ["foreign", "trial"],
  ["copy", "trial"],
  ["drifted", "deprecated"],
  ["orphan", "trial"],
];

const linkBadges = (row) =>
  LINK_KINDS.filter(([key]) => row[key])
    .map(([key, tone]) => `<span class="badge${tone ? ` ${tone}` : ""}">${row[key]} ${key}</span>`)
    .join(" ");

const linksSection = (links) => {
  if (!links || links.length === 0) return "";
  const total = links.reduce((sum, row) => sum + row.expected, 0);
  return `
    <section class="card">
      <h2>Harness links</h2>
      <p class="summary">${total} expected link${total === 1 ? "" : "s"} across ${links.length} harness${links.length === 1 ? "" : "es"}.</p>
      <ul class="links">${links
        .map(
          (row) =>
            `<li><span class="path">${escapeHtml(row.target)}</span>${row.present ? linkBadges(row) : '<span class="badge">harness folder not found</span>'}</li>`,
        )
        .join("")}</ul>
    </section>`;
};

const sinceSection = (since) => {
  if (!since) return "";
  // Polarity: -1 = lower is better (problems), +1 = higher is better (evals), 0 = neutral.
  const entries = [
    ["assets", since.assets, 0],
    ["problems", since.problems, -1],
    ["warnings", since.warnings, -1],
    ["notes", since.notes, -1],
    ["eval results", since.evals, 1],
    ["eval tasks", since.evalTasks, 1],
    ["assets without evidence", since.unaccounted, -1],
  ];
  const chips = (label, list, kind) =>
    list && list.length
      ? `<p class="summary">${label}: ${list.map((item) => `<span class="badge ${kind}">${escapeHtml(item)}</span>`).join(" ")}</p>`
      : "";
  return `
    <section class="card">
      <h2>Since the baseline</h2>
      <ul class="since-list">${entries
        .map(([label, value, polarity]) => {
          const delta = Number(value) || 0;
          const good = delta * polarity;
          const tone = good < 0 ? " is-up" : good > 0 ? " is-down" : "";
          return `<li><span class="delta${tone}">${delta > 0 ? `+${delta}` : delta}</span> ${escapeHtml(label)}</li>`;
        })
        .join("")}</ul>
      ${chips("New assets", since.newAssets, "active")}
      ${chips("Removed assets", since.removedAssets, "deprecated")}
      ${
        since.newFindings && since.newFindings.length
          ? `<p class="summary">New findings (${since.newFindings.length})</p><ul class="broken">${since.newFindings
              .map((text) => `<li>${escapeHtml(text)}</li>`)
              .join("")}</ul>`
          : ""
      }
      ${
        since.resolvedFindings && since.resolvedFindings.length
          ? `<p class="summary">Resolved since the baseline (${since.resolvedFindings.length})</p><ul class="resolved">${since.resolvedFindings
              .map((text) => `<li>${escapeHtml(text)}</li>`)
              .join("")}</ul>`
          : ""
      }
    </section>`;
};

const catalogueSection = (catalogue) => {
  const types = [...new Set(catalogue.map((row) => row.type))].sort();
  return `
    <section class="card">
      <h2>Catalogue</h2>
      <p class="summary">One row per INDEX.md entry</p>
      <div class="toolbar">
        <input id="filter-search" type="search" placeholder="Search name, path or description…" aria-label="Search the catalogue" />
        <select id="filter-type" aria-label="Filter by type">
          <option value="all">All types</option>
          ${types.map((type) => `<option value="${escapeHtml(type)}">${escapeHtml(type)}</option>`).join("")}
        </select>
        <select id="filter-status" aria-label="Filter by status">
          <option value="all">All statuses</option>
          <option value="active">active</option>
          <option value="trial">trial</option>
          <option value="deprecated">deprecated</option>
        </select>
        <select id="filter-sort" aria-label="Sort by">
          <option value="name">Sort: name</option>
          <option value="type">Sort: type</option>
        </select>
        <p class="count" id="filter-count" role="status" aria-live="polite">${catalogue.length} of ${catalogue.length} assets</p>
      </div>
      ${
        catalogue.length === 0
          ? `<p class="empty">The catalogue is empty — nothing is listed yet.</p>`
          : `<div class="table-wrap"><table class="catalogue">
        <thead><tr><th id="th-type" aria-sort="none">Type</th><th id="th-name" aria-sort="none">Name</th><th>Description</th><th>Harnesses</th><th>Status</th><th>Last mentioned</th></tr></thead>
        <tbody>${catalogue
          .map((row) => {
            const harnesses = row.harnesses && row.harnesses.length ? row.harnesses.map(escapeHtml).join(", ") : "any";
            return `<tr class="asset" id="${escapeHtml(anchorOf(row))}" data-type="${escapeHtml(row.type)}" data-status="${escapeHtml(row.status)}">
          <td><span class="badge">${escapeHtml(row.type)}</span></td>
          <td><span class="path">${escapeHtml(row.path)}</span></td>
          <td class="desc">${escapeHtml(row.description || "—")}</td>
          <td>${harnesses === "any" ? '<span class="dash">any</span>' : harnesses}</td>
          <td><span class="badge ${escapeHtml(row.status)}">${escapeHtml(row.status)}</span></td>
          <td>${row.lastMentioned ? escapeHtml(row.lastMentioned) : '<span class="dash">—</span>'}</td>
        </tr>`;
          })
          .join("")}</tbody>
      </table></div>`
      }
    </section>`;
};

// The machine panels are opt-in, and an empty "last mentioned" cell otherwise reads as a
// fact about the workspace. Name the flags that were not used, so "—" cannot be mistaken
// for "never used".
const scanNote = (stale, links) => {
  const omitted = [!stale && "transcripts (--usage)", !links && "harness links (--links)"].filter(Boolean);
  return omitted.length ? `<p class="scan-note">Not scanned: ${omitted.join(" and ")}.</p>` : "";
};

/**
 * render(data, { layout = "signal" } = {}) → string
 *
 * The whole page: stats, findings (ranked), pipeline, eval coverage, context budget,
 * dead weight and harness links when the snapshot carries them, then the catalogue.
 * `layout` picks the stylesheet branch (`layout-signal` or `layout-editorial`); both
 * share the markup.
 */
export function render(data, { layout = "signal" } = {}) {
  const chosen = LAYOUTS.has(layout) ? layout : "signal";
  const {
    stats,
    findings,
    pipeline,
    evals,
    evalTasks = evals.length,
    evalsUnrecorded = [],
    catalogue,
    coverage = [],
    evidenceStale = null,
    budget = null,
    stale = null,
    links = null,
    since = null,
  } = data;
  const machine = [staleSection(stale), linksSection(links)].filter(Boolean).join("");

  return `<!doctype html>
<html lang="en" class="layout-${chosen}">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>PerAc workspace report</title>
<style>${STYLES}</style>
</head>
<body>
<header class="masthead">
  <div>
    <p class="eyebrow">PerAc workspace</p>
    <h1>Workspace report</h1>
  </div>
  <p class="meta">${stats.assets} assets · ${stats.problems} problems · ${stats.harnesses} harnesses</p>
</header>

${scanNote(stale, links)}

<div class="stats">
  <div class="stat"><span class="value">${stats.assets}</span><span class="label">assets</span></div>
  <div class="stat"><span class="value">${stats.skills}</span><span class="label">skills</span></div>
  <div class="stat"><span class="value">${stats.harnesses}</span><span class="label">harnesses</span></div>
  <div class="stat${stats.problems ? " is-problem" : ""}"><span class="value">${stats.problems}</span><span class="label">problems</span></div>
</div>

${sinceSection(since)}

<div class="panels">
  ${findingsSection(findings, catalogue)}
  ${pipelineSection(pipeline)}
</div>

<div class="panels">
  ${evalsSection(evals, evalTasks, evalsUnrecorded, coverage, evidenceStale)}
  ${budgetSection(budget)}
</div>

${machine ? `<div class="panels">${machine}</div>` : ""}

${catalogueSection(catalogue)}

<p class="footnote">Generated by <code>node bin/perac report</code> from INDEX.md, the asset folders, evals/results and the check rules. The filters run in this page; no request leaves it.</p>

<script id="filter-script">${FILTER_SCRIPT}</script>
</body>
</html>
`;
}
