import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  applyPrune,
  getHooksStatus,
  getUsageAndPrune,
  installHooks,
  listTelemetryEvents,
  summarizeSyncActions,
  syncHarnesses,
  type AssetStatus,
  type HarnessKind,
  type HookInstallStatus,
  type PruneVerdict,
  type TelemetryEvent,
  type UsagePruneDto,
  type UsageRow,
} from "../api";
import {
  countActionableDeprecations,
  formatUtcDay,
  groupPruneCards,
  isPruneScanStale,
  parseStaleDaysDraft,
  type PruneScanParams,
} from "./viewHelpers";

interface UsagePruneProps {
  defaultStaleDays: number;
  focusHooksRequested?: boolean;
  onConsumeFocusHooks?: () => void;
  onRefresh: () => Promise<void>;
  onError: (err: unknown) => void;
}

type UsageSortKey = "asset" | "type" | "hits" | "first" | "last";
type SortDir = "asc" | "desc";

const PRUNE_VERDICT_BADGE: Record<PruneVerdict, string> = {
  deprecate: "badge badge-err",
  narrow: "badge badge-warn",
  keep: "badge badge-ok",
};

const ASSET_STATUS_BADGE: Record<AssetStatus, string> = {
  active: "badge badge-ok",
  trial: "badge badge-warn",
  deprecated: "badge badge-neutral",
};

const DAYS_OPTIONS: readonly { value: number; label: string }[] = [
  { value: 30, label: "Last 30 days" },
  { value: 90, label: "Last 90 days" },
  { value: 0, label: "All time" },
];

const HOOK_TARGETS: readonly HarnessKind[] = ["claude", "gemini"];

function telemetryDecisionBadge(decision: string | null): string {
  if (decision === "block" || decision === "deny") {
    return "badge badge-err";
  }
  if (decision === "warn") {
    return "badge badge-warn";
  }
  if (decision === "allow" || decision === "ok") {
    return "badge badge-ok";
  }
  return "badge badge-info";
}

export function UsagePruneView({
  defaultStaleDays,
  focusHooksRequested,
  onConsumeFocusHooks,
  onRefresh,
  onError,
}: UsagePruneProps) {
  const [days, setDays] = useState<number>(30);
  const [staleDaysDraft, setStaleDaysDraft] = useState<string>(
    String(defaultStaleDays),
  );
  const parsedStaleDays = parseStaleDaysDraft(staleDaysDraft);
  const staleDaysRef = useRef<number>(defaultStaleDays);
  if (parsedStaleDays !== null) {
    staleDaysRef.current = parsedStaleDays;
  }

  const [data, setData] = useState<UsagePruneDto | null>(null);
  const [scannedParams, setScannedParams] = useState<PruneScanParams | null>(
    null,
  );
  const [scanning, setScanning] = useState(true);
  const [applyingPrune, setApplyingPrune] = useState(false);
  const [actionSummary, setActionSummary] = useState<string | null>(null);

  const [hooksStatus, setHooksStatus] = useState<HookInstallStatus[]>([]);
  const [selectedHookTargets, setSelectedHookTargets] = useState<HarnessKind[]>([
    ...HOOK_TARGETS,
  ]);
  const [loadingHooks, setLoadingHooks] = useState(false);
  const [hookPlanResults, setHookPlanResults] = useState<
    HookInstallStatus[] | null
  >(null);
  const [hookPlanApplied, setHookPlanApplied] = useState(false);

  const [telemetryEvents, setTelemetryEvents] = useState<TelemetryEvent[]>([]);
  const [loadingTelemetry, setLoadingTelemetry] = useState(false);
  const hooksSectionRef = useRef<HTMLElement | null>(null);

  const [sortKey, setSortKey] = useState<UsageSortKey>("hits");
  const [sortDir, setSortDir] = useState<SortDir>("desc");

  const loadRuntimeData = useCallback(async () => {
    setLoadingHooks(true);
    setLoadingTelemetry(true);
    try {
      const [status, events] = await Promise.all([
        getHooksStatus(),
        listTelemetryEvents(50),
      ]);
      setHooksStatus(status);
      setTelemetryEvents(events);
    } catch (err) {
      onError(err);
    } finally {
      setLoadingHooks(false);
      setLoadingTelemetry(false);
    }
  }, [onError]);

  const runScan = useCallback(
    async (targetDays: number, targetStaleDays: number) => {
      setScanning(true);
      try {
        const res = await getUsageAndPrune({
          days: targetDays,
          staleDays: targetStaleDays,
        });
        setData(res);
        setScannedParams({ days: targetDays, staleDays: targetStaleDays });
      } catch (err) {
        onError(err);
      } finally {
        setScanning(false);
      }
    },
    [onError],
  );

  useEffect(() => {
    setStaleDaysDraft(String(defaultStaleDays));
    staleDaysRef.current = defaultStaleDays;
  }, [defaultStaleDays]);

  useEffect(() => {
    void runScan(days, staleDaysRef.current);
  }, [runScan, days, defaultStaleDays]);

  useEffect(() => {
    void loadRuntimeData();
  }, [loadRuntimeData]);

  useEffect(() => {
    if (!focusHooksRequested) {
      return;
    }
    onConsumeFocusHooks?.();
    void loadRuntimeData();
    hooksSectionRef.current?.scrollIntoView?.({ behavior: "smooth" });
  }, [focusHooksRequested, onConsumeFocusHooks, loadRuntimeData]);

  const sortedRows = useMemo(() => {
    const rows = [...(data?.scan.rows ?? [])];
    rows.sort((a: UsageRow, b: UsageRow) => {
      let cmp = 0;
      switch (sortKey) {
        case "asset":
          cmp = a.name.localeCompare(b.name);
          break;
        case "type":
          cmp = a.asset_type.localeCompare(b.asset_type);
          break;
        case "hits":
          cmp = a.count - b.count;
          break;
        case "first":
          cmp = a.first_ms - b.first_ms;
          break;
        case "last":
          cmp = a.last_ms - b.last_ms;
          break;
      }
      if (cmp === 0) {
        cmp = a.name.localeCompare(b.name);
      }
      return sortDir === "asc" ? cmp : -cmp;
    });
    return rows;
  }, [data, sortKey, sortDir]);

  const groupedCards = useMemo(
    () => groupPruneCards(data?.cards ?? []),
    [data],
  );

  const actionableCount = useMemo(
    () => countActionableDeprecations(data?.cards ?? []),
    [data],
  );

  const alreadyDeprecatedCount = useMemo(
    () =>
      groupedCards.deprecate.filter((c) => c.status === "deprecated").length,
    [groupedCards],
  );

  function toggleSort(key: UsageSortKey) {
    if (sortKey === key) {
      setSortDir((prev) => (prev === "asc" ? "desc" : "asc"));
    } else {
      setSortKey(key);
      setSortDir(key === "hits" || key === "first" || key === "last" ? "desc" : "asc");
    }
  }

  function sortIndicator(key: UsageSortKey): string {
    if (sortKey !== key) {
      return "";
    }
    return sortDir === "asc" ? " ▲" : " ▼";
  }

  const scanStale =
    parsedStaleDays === null ||
    isPruneScanStale({ days, staleDays: parsedStaleDays }, scannedParams);

  async function handleDeprecateAndSync() {
    if (
      !data ||
      !scannedParams ||
      scanStale ||
      data.scan.files === 0 ||
      actionableCount === 0 ||
      applyingPrune
    ) {
      return;
    }
    setApplyingPrune(true);
    setActionSummary(null);
    let pruneSucceeded = false;
    let refreshedAfterSync = false;
    try {
      const deprecatedPaths = await applyPrune({
        days: scannedParams.days,
        staleDays: scannedParams.staleDays,
      });
      pruneSucceeded = true;
      const syncReport = await syncHarnesses({ apply: true });
      const syncSummary = summarizeSyncActions(syncReport);
      setActionSummary(
        deprecatedPaths.length === 0
          ? `No new assets were deprecated; re-synced harnesses (${syncSummary.applied} applied, ${syncSummary.skipped} skipped).`
          : `Deprecated ${deprecatedPaths.length} asset(s) (${deprecatedPaths.join(", ")}) and re-synced harnesses (${syncSummary.applied} applied, ${syncSummary.skipped} skipped).`,
      );
      await Promise.all([
        runScan(scannedParams.days, scannedParams.staleDays),
        onRefresh(),
      ]);
      refreshedAfterSync = true;
    } catch (err) {
      onError(err);
    } finally {
      if (pruneSucceeded && !refreshedAfterSync) {
        await Promise.allSettled([
          runScan(scannedParams.days, scannedParams.staleDays),
          onRefresh(),
        ]);
      }
      setApplyingPrune(false);
    }
  }

  function toggleHookTarget(target: HarnessKind, checked: boolean) {
    setSelectedHookTargets((prev) =>
      checked
        ? prev.includes(target)
          ? prev
          : [...prev, target]
        : prev.filter((item) => item !== target),
    );
  }

  async function handleInstallHooks(apply: boolean) {
    if (loadingHooks || selectedHookTargets.length === 0) {
      return;
    }
    setLoadingHooks(true);
    try {
      const res = await installHooks({
        targets: selectedHookTargets,
        apply,
      });
      setHookPlanResults(res);
      setHookPlanApplied(apply);
      if (apply) {
        const fresh = await getHooksStatus();
        setHooksStatus(fresh);
        await onRefresh();
      }
    } catch (err) {
      onError(err);
    } finally {
      setLoadingHooks(false);
    }
  }

  const busy = scanning || applyingPrune;
  const zeroFiles = !data || data.scan.files === 0;
  const deprecateDisabledReason = !data || !scannedParams
    ? "Waiting for transcript scan to finish."
    : parsedStaleDays === null
      ? "Enter a valid stale days window (1–3650) and click Scan Transcripts."
      : scanStale
        ? "Parameters changed — click Scan Transcripts to refresh scorecard before deprecating."
        : data.scan.files === 0
          ? "Disabled: 0 transcript files scanned — PerAc refuses to mass-deprecate without transcript evidence."
          : actionableCount === 0
            ? "Disabled: 0 actionable deprecate candidates remain."
            : null;

  return (
    <>
      <section className="card" aria-label="Transcript scan controls">
        <div className="section-header">
          <div>
            <h2 className="section-title">Transcript Usage &amp; Pruning</h2>
            <p className="section-subtitle">
              Scans local harness session transcripts to measure real asset
              usage and build a pruning scorecard.
            </p>
          </div>
          <div className="toolbar-group">
            <label className="control-label" htmlFor="usage-days-select">
              Window
            </label>
            <select
              id="usage-days-select"
              className="select"
              value={days}
              disabled={busy}
              onChange={(e) => setDays(Number(e.target.value))}
            >
              {DAYS_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>

            <label className="control-label" htmlFor="usage-stale-days">
              Stale after (days)
            </label>
            <input
              id="usage-stale-days"
              type="number"
              min={1}
              max={3650}
              className="input stale-days-input mono"
              value={staleDaysDraft}
              disabled={busy}
              onChange={(e) => setStaleDaysDraft(e.target.value)}
            />

            <button
              type="button"
              className="btn btn-primary"
              disabled={busy || parsedStaleDays === null}
              onClick={() => {
                if (parsedStaleDays !== null) {
                  void Promise.all([
                    runScan(days, parsedStaleDays),
                    loadRuntimeData(),
                  ]);
                }
              }}
            >
              {scanning ? "Scanning…" : "Scan Transcripts"}
            </button>
          </div>
        </div>

        {data && (
          <div className="toolbar" style={{ marginTop: 8 }}>
            <div className="toolbar-group">
              <span className="badge badge-neutral mono">
                {data.scan.files} file(s) scanned
              </span>
              <span className="badge badge-neutral mono">
                {data.scan.lines} line(s) scanned
              </span>
              <span className="badge badge-info">
                {data.scan.rows.length} used asset(s)
              </span>
              <span
                className={
                  data.scan.guardrail_events > 0
                    ? "badge badge-warn mono"
                    : "badge badge-neutral mono"
                }
              >
                {data.scan.guardrail_events} guardrail event(s)
              </span>
            </div>
          </div>
        )}

        {data && data.scan.unsupported_sources.length > 0 && (
          <div className="banner banner-warn" style={{ marginTop: 12 }}>
            <span className="banner-message">
              Transcript scanning is not supported for:{" "}
              <strong className="mono">
                {data.scan.unsupported_sources.join(", ")}
              </strong>
              . Usage counts only reflect supported local transcript logs.
            </span>
          </div>
        )}

        {actionSummary && (
          <div className="banner banner-success" style={{ marginTop: 12 }}>
            <span className="banner-message">{actionSummary}</span>
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              onClick={() => setActionSummary(null)}
            >
              Dismiss
            </button>
          </div>
        )}
      </section>

      <section className="card" aria-label="Transcript usage table">
        <div className="section-header">
          <div>
            <h2 className="section-title">Observed Asset Usage</h2>
            <p className="section-subtitle">
              Click any column header to sort by asset, type, hits, or dates.
            </p>
          </div>
        </div>

        {!data ? (
          <div className="empty-state">Scanning local transcripts…</div>
        ) : sortedRows.length === 0 ? (
          <div className="empty-state">
            {data.scan.files === 0
              ? "No transcript files were found for the selected window."
              : "No catalogued assets were referenced in the scanned transcripts."}
          </div>
        ) : (
          <div className="table-scroll">
            <table className="action-table">
              <thead>
                <tr>
                  <th>
                    <button
                      type="button"
                      className="sort-header-btn"
                      onClick={() => toggleSort("asset")}
                    >
                      Asset{sortIndicator("asset")}
                    </button>
                  </th>
                  <th>
                    <button
                      type="button"
                      className="sort-header-btn"
                      onClick={() => toggleSort("type")}
                    >
                      Type{sortIndicator("type")}
                    </button>
                  </th>
                  <th>
                    <button
                      type="button"
                      className="sort-header-btn"
                      onClick={() => toggleSort("hits")}
                    >
                      Hits{sortIndicator("hits")}
                    </button>
                  </th>
                  <th>
                    <button
                      type="button"
                      className="sort-header-btn"
                      onClick={() => toggleSort("first")}
                    >
                      First{sortIndicator("first")}
                    </button>
                  </th>
                  <th>
                    <button
                      type="button"
                      className="sort-header-btn"
                      onClick={() => toggleSort("last")}
                    >
                      Last{sortIndicator("last")}
                    </button>
                  </th>
                </tr>
              </thead>
              <tbody>
                {sortedRows.map((row) => (
                  <tr key={`${row.asset_type}:${row.name}`}>
                    <td className="mono">{row.name}</td>
                    <td>
                      <span className="badge badge-info">{row.asset_type}</span>
                    </td>
                    <td className="mono">{row.count}</td>
                    <td className="mono">{formatUtcDay(row.first_ms)}</td>
                    <td className="mono">{formatUtcDay(row.last_ms)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <section className="card" aria-label="Pruning scorecard">
        <div className="section-header">
          <div>
            <h2 className="section-title">Pruning Scorecard</h2>
            <p className="section-subtitle">
              {actionableCount > 0
                ? `${actionableCount} active/trial asset(s) flagged for deprecation${alreadyDeprecatedCount > 0 ? ` (${alreadyDeprecatedCount} already deprecated)` : ""}.`
                : `0 actionable asset(s) to deprecate${alreadyDeprecatedCount > 0 ? ` (${alreadyDeprecatedCount} already deprecated)` : ""}.`}
            </p>
          </div>

          <div className="toolbar-group">
            <button
              type="button"
              className="btn btn-primary"
              disabled={busy || zeroFiles || actionableCount === 0 || scanStale}
              title={deprecateDisabledReason ?? undefined}
              onClick={() => void handleDeprecateAndSync()}
            >
              {applyingPrune
                ? "Deprecating & Re-Syncing…"
                : `Deprecate & Re-Sync (${actionableCount})`}
            </button>
          </div>
        </div>

        {deprecateDisabledReason && (
          <p className="section-subtitle" style={{ marginBottom: 12 }}>
            {deprecateDisabledReason}
          </p>
        )}

        <div className="prune-summary-grid">
          <div className="prune-stat-card prune-stat-deprecate">
            <span className="kpi-label">Deprecate</span>
            <div className="kpi-value">{groupedCards.deprecate.length}</div>
            <span className="section-subtitle">
              {actionableCount} actionable · {alreadyDeprecatedCount} already
              deprecated
            </span>
          </div>
          <div className="prune-stat-card prune-stat-narrow">
            <span className="kpi-label">Narrow</span>
            <div className="kpi-value">{groupedCards.narrow.length}</div>
            <span className="section-subtitle">
              Tighten trigger description or scope
            </span>
          </div>
          <div className="prune-stat-card prune-stat-keep">
            <span className="kpi-label">Keep</span>
            <div className="kpi-value">{groupedCards.keep.length}</div>
            <span className="section-subtitle">
              Observed in recent usage or evals
            </span>
          </div>
        </div>

        {!data ? (
          <div className="empty-state" style={{ marginTop: 12 }}>
            Building pruning scorecard…
          </div>
        ) : data.cards.length === 0 ? (
          <div className="empty-state" style={{ marginTop: 12 }}>
            No skills or agents found in catalogue to evaluate for pruning.
          </div>
        ) : (
          <div className="table-scroll" style={{ marginTop: 12 }}>
            <table className="action-table">
              <thead>
                <tr>
                  <th>Path</th>
                  <th>Status</th>
                  <th>Hits</th>
                  <th>Last</th>
                  <th>Eval</th>
                  <th>Verdict</th>
                  <th>Reason</th>
                </tr>
              </thead>
              <tbody>
                {data.cards.map((card) => (
                  <tr key={card.path}>
                    <td className="mono">{card.path}</td>
                    <td>
                      <span className={ASSET_STATUS_BADGE[card.status]}>
                        {card.status}
                      </span>
                    </td>
                    <td className="mono">{card.hits}</td>
                    <td className="mono">{card.last ?? "—"}</td>
                    <td>
                      <span
                        className={
                          card.has_eval_result
                            ? "badge badge-ok"
                            : "badge badge-neutral"
                        }
                      >
                        {card.has_eval_result ? "yes" : "no"}
                      </span>
                    </td>
                    <td>
                      <span className={PRUNE_VERDICT_BADGE[card.verdict]}>
                        {card.verdict}
                      </span>
                    </td>
                    <td>{card.reason}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <section
        ref={hooksSectionRef}
        className="card"
        aria-label="Runtime Guardrails and Hooks"
      >
          <div className="section-header">
            <div>
              <h2 className="section-title">Runtime Guardrails &amp; Hooks</h2>
              <p className="section-subtitle">
                Installs deterministic <code className="mono">perac hook</code>{" "}
                pre-tool guardrails, prompt hints, and post-tool telemetry for
                Claude Code and Gemini CLI (dry-run by default).
              </p>
            </div>
            <div className="toolbar-group">
              {HOOK_TARGETS.map((target) => (
                <label key={target} className="checkbox-pill">
                  <input
                    type="checkbox"
                    checked={selectedHookTargets.includes(target)}
                    disabled={loadingHooks}
                    onChange={(e) => toggleHookTarget(target, e.target.checked)}
                  />
                  <span>{target}</span>
                </label>
              ))}
              <button
                type="button"
                className="btn btn-sm"
                disabled={loadingHooks || selectedHookTargets.length === 0}
                onClick={() => void handleInstallHooks(false)}
              >
                Preview Hooks (Dry-Run)
              </button>
              <button
                type="button"
                className="btn btn-sm btn-primary"
                disabled={loadingHooks || selectedHookTargets.length === 0}
                onClick={() => void handleInstallHooks(true)}
              >
                {loadingHooks ? "Working…" : "Install Hooks (Apply)"}
              </button>
            </div>
          </div>

          {hooksStatus.length === 0 ? (
            <div className="empty-state">
              {loadingHooks
                ? "Inspecting harness hook settings…"
                : "No hook status entries available."}
            </div>
          ) : (
            <div className="hooks-grid">
              {hooksStatus.map((item) => (
                <div key={item.harness} className="hook-status-card">
                  <div className="harness-card-head">
                    <span className="harness-name">{item.harness}</span>
                    {!item.supported ? (
                      <span className="badge badge-neutral">Unsupported</span>
                    ) : item.installed ? (
                      <span className="badge badge-ok">Installed</span>
                    ) : (
                      <span className="badge badge-warn">Not installed</span>
                    )}
                  </div>
                  <div className="guided-action-reason mono">
                    {item.action}
                  </div>
                  {item.note && (
                    <div className="guided-action-reason">{item.note}</div>
                  )}
                </div>
              ))}
            </div>
          )}

          {hookPlanResults && (
            <div className="plugin-sync-output">
              <div className="section-header" style={{ marginBottom: 8 }}>
                <strong>
                  Hook Install{" "}
                  {hookPlanApplied ? "Applied" : "Dry-Run Preview"}
                </strong>
                <button
                  type="button"
                  className="btn btn-sm btn-ghost"
                  onClick={() => setHookPlanResults(null)}
                >
                  Dismiss
                </button>
              </div>
              <div className="table-scroll">
                <table className="action-table">
                  <thead>
                    <tr>
                      <th>Harness</th>
                      <th>Supported</th>
                      <th>Action</th>
                      <th>State</th>
                      <th>Backup</th>
                    </tr>
                  </thead>
                  <tbody>
                    {hookPlanResults.map((row) => (
                      <tr key={`plan-${row.harness}`}>
                        <td>{row.harness}</td>
                        <td>{row.supported ? "yes" : "no"}</td>
                        <td className="mono">{row.action}</td>
                        <td>
                          <span
                            className={
                              row.applied
                                ? "badge badge-ok"
                                : row.supported
                                  ? "badge badge-info"
                                  : "badge badge-neutral"
                            }
                          >
                            {row.applied
                              ? "applied"
                              : row.supported
                                ? "planned"
                                : "skipped"}
                          </span>
                        </td>
                        <td className="mono">{row.backup ?? "—"}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )}
        </section>

        <section
          className="card"
          aria-label="Live Guardrail and Telemetry Activity Feed"
        >
          <div className="section-header">
            <div>
              <h2 className="section-title">
                Live Guardrail &amp; Telemetry Activity Feed
              </h2>
              <p className="section-subtitle">
                Recent pre-tool guardrail blocks/warnings and post-tool asset
                telemetry from <code className="mono">.perac-telemetry/events.jsonl</code>.
              </p>
            </div>
            <div className="toolbar-group">
              <span className="badge badge-neutral mono">
                {telemetryEvents.length} recent event(s)
              </span>
              <button
                type="button"
                className="btn btn-sm"
                disabled={loadingTelemetry}
                onClick={() => void loadRuntimeData()}
              >
                {loadingTelemetry ? "Refreshing…" : "Refresh Feed"}
              </button>
            </div>
          </div>

          {telemetryEvents.length === 0 ? (
            <div className="empty-state">
              No runtime telemetry or guardrail events recorded yet.
            </div>
          ) : (
            <div className="table-scroll">
              <table className="action-table">
                <thead>
                  <tr>
                    <th>Timestamp</th>
                    <th>Harness</th>
                    <th>Event</th>
                    <th>Decision</th>
                    <th>Tool / Asset</th>
                    <th>Rule</th>
                  </tr>
                </thead>
                <tbody>
                  {telemetryEvents.map((ev, idx) => (
                    <tr key={`${ev.ts}-${ev.harness}-${ev.event}-${idx}`}>
                      <td className="mono">{ev.ts}</td>
                      <td>{ev.harness}</td>
                      <td className="mono">{ev.event}</td>
                      <td>
                        {ev.decision ? (
                          <span className={telemetryDecisionBadge(ev.decision)}>
                            {ev.decision}
                          </span>
                        ) : (
                          <span className="badge badge-neutral">recorded</span>
                        )}
                      </td>
                      <td className="mono">
                        {[ev.tool, ev.asset].filter(Boolean).join(" · ") || "—"}
                      </td>
                      <td className="mono">{ev.rule_id ?? "—"}</td>
                    </tr>
                  ))}
                </tbody>
          </table>
        </div>
      )}
    </section>
  </>
  );
}
