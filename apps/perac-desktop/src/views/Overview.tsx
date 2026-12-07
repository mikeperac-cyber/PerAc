import { useEffect, useMemo, useState } from "react";
import {
  HARNESS_ORDER,
  getGuide,
  openInEditor,
  repairHarnesses,
  summarizeSyncActions,
  syncHarnesses,
  type ActionPriority,
  type DoctorReport,
  type Finding,
  type GuideReport,
  type GuidedAction,
  type HarnessHealth,
  type HarnessKind,
  type OverviewDto,
  type Severity,
  type SyncReport,
} from "../api";
import { healthScoreTone } from "./viewHelpers";

export type AppNavTab = "overview" | "guidance" | "catalogue" | "routing" | "usage";

interface OverviewProps {
  overview: OverviewDto | null;
  loading: boolean;
  budgetLimit: number | null;
  onRefresh: () => Promise<void>;
  onNavigate: (tab: AppNavTab) => void;
  onError: (err: unknown) => void;
}

type ActionOutput =
  | { kind: "sync"; label: string; report: SyncReport }
  | { kind: "repair"; label: string; report: DoctorReport };

const SEVERITY_RANK: Record<Severity, number> = {
  problem: 0,
  warning: 1,
  note: 2,
};

const SEVERITY_BADGE: Record<Severity, string> = {
  problem: "badge badge-err",
  warning: "badge badge-warn",
  note: "badge badge-info",
};

const PRIORITY_BADGE: Record<ActionPriority, string> = {
  critical: "badge badge-err",
  high: "badge badge-warn",
  medium: "badge badge-info",
  low: "badge badge-neutral",
};

const PRIORITY_LABEL: Record<ActionPriority, string> = {
  critical: "Critical",
  high: "High",
  medium: "Medium",
  low: "Low",
};

const RING_RADIUS = 48;
const RING_CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS;

function sortFindings(details: readonly Finding[]): Finding[] {
  return [...details].sort(
    (a, b) => SEVERITY_RANK[a.severity] - SEVERITY_RANK[b.severity],
  );
}

function harnessCardStatus(h: HarnessHealth): {
  label: string;
  badgeClass: string;
} {
  if (!h.present) {
    return { label: "Not detected", badgeClass: "badge badge-neutral" };
  }
  if (h.dangling > 0 || h.drifted > 0) {
    return { label: "Needs repair", badgeClass: "badge badge-err" };
  }
  if (h.missing > 0 || h.foreign > 0 || h.orphan > 0 || h.copy > 0) {
    return { label: "Attention", badgeClass: "badge badge-warn" };
  }
  return { label: "Healthy", badgeClass: "badge badge-ok" };
}

export function OverviewView({
  overview,
  loading,
  budgetLimit,
  onRefresh,
  onNavigate,
  onError,
}: OverviewProps) {
  const [selectedProfile, setSelectedProfile] = useState<string>("");
  const [severityFilter, setSeverityFilter] = useState<Severity | "all">("all");
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [actionOutput, setActionOutput] = useState<ActionOutput | null>(null);
  const [showSkipped, setShowSkipped] = useState(false);
  const [liveGuide, setLiveGuide] = useState<GuideReport | null>(null);
  const [loadingUsageGuide, setLoadingUsageGuide] = useState(false);
  const [copiedActionId, setCopiedActionId] = useState<string | null>(null);

  useEffect(() => {
    setLiveGuide(null);
  }, [overview]);

  const rankedFindings = useMemo(
    () => (overview ? sortFindings(overview.checks.details) : []),
    [overview],
  );

  const visibleFindings = useMemo(() => {
    if (severityFilter === "all") {
      return rankedFindings;
    }
    return rankedFindings.filter((f) => f.severity === severityFilter);
  }, [rankedFindings, severityFilter]);

  const orderedHarnesses = useMemo(() => {
    const byTarget = new Map<HarnessKind, HarnessHealth>();
    for (const item of overview?.doctor.per_harness ?? []) {
      byTarget.set(item.target, item);
    }
    return HARNESS_ORDER.map(
      (target) =>
        byTarget.get(target) ?? {
          target,
          present: false,
          linked: 0,
          missing: 0,
          dangling: 0,
          foreign: 0,
          copy: 0,
          drifted: 0,
          orphan: 0,
          expected: 0,
        },
    );
  }, [overview]);

  const totalDriftedOrDangling = useMemo(
    () =>
      orderedHarnesses.reduce(
        (acc, h) => acc + h.drifted + h.dangling,
        0,
      ),
    [orderedHarnesses],
  );

  const healthyHarnesses = useMemo(
    () =>
      orderedHarnesses.filter(
        (h) =>
          h.present &&
          h.drifted === 0 &&
          h.dangling === 0 &&
          h.missing === 0 &&
          h.foreign === 0 &&
          h.orphan === 0 &&
          h.copy === 0,
      ).length,
    [orderedHarnesses],
  );

  const maxProfileTokens = useMemo(() => {
    if (!overview) {
      return 1;
    }
    return Math.max(
      1,
      budgetLimit ?? 0,
      ...overview.profileBudgets.map((p) => p.tokens),
    );
  }, [overview, budgetLimit]);

  if (!overview) {
    return (
      <div className="card empty-state">
        {loading
          ? "Loading workspace overview…"
          : "No workspace overview loaded yet."}
      </div>
    );
  }

  const overBudget =
    budgetLimit !== null && overview.totalTokens > budgetLimit;
  const activeGuide = liveGuide ?? overview.guide;
  const clampedScore = Math.max(0, Math.min(100, activeGuide.health_score));
  const scoreTone = healthScoreTone(clampedScore);
  const ringOffset = RING_CIRCUMFERENCE * (1 - clampedScore / 100);

  async function handleSync(target: HarnessKind | null, apply: boolean) {
    const key = `sync-${target ?? "all"}-${apply ? "apply" : "dry"}`;
    setBusyAction(key);
    try {
      const profile = selectedProfile || null;
      const report = await syncHarnesses({ target, profile, apply });
      const targetLabel = target ?? "All Harnesses";
      const profileSuffix = profile ? ` (profile: ${profile})` : "";
      setShowSkipped(false);
      setActionOutput({
        kind: "sync",
        label: `${apply ? "Sync Applied" : "Sync Dry-Run Preview"} — ${targetLabel}${profileSuffix}`,
        report,
      });
      if (apply) {
        await onRefresh();
      }
    } catch (err) {
      onError(err);
    } finally {
      setBusyAction(null);
    }
  }

  async function handleRepair(target: HarnessKind | null, apply: boolean) {
    const key = `repair-${target ?? "all"}-${apply ? "apply" : "dry"}`;
    setBusyAction(key);
    try {
      const report = await repairHarnesses({ target, apply });
      const targetLabel = target ?? "All Harnesses";
      setActionOutput({
        kind: "repair",
        label: `${apply ? "Repair Applied" : "Repair Dry-Run Preview"} — ${targetLabel}`,
        report,
      });
      if (apply) {
        await onRefresh();
      }
    } catch (err) {
      onError(err);
    } finally {
      setBusyAction(null);
    }
  }

  const syncSummary =
    actionOutput?.kind === "sync"
      ? summarizeSyncActions(actionOutput.report)
      : null;

  async function handleIncludeUsageInScore() {
    setLoadingUsageGuide(true);
    try {
      const next = await getGuide(true);
      setLiveGuide(next);
    } catch (err) {
      onError(err);
    } finally {
      setLoadingUsageGuide(false);
    }
  }

  async function handleCopyCli(action: GuidedAction) {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(action.cli_command);
        setCopiedActionId(action.id);
        window.setTimeout(() => {
          setCopiedActionId((curr) => (curr === action.id ? null : curr));
        }, 1600);
      }
    } catch (err) {
      onError(err);
    }
  }

  async function handleOpenTarget(path: string) {
    setBusyAction(`open:${path}`);
    try {
      await openInEditor(path);
    } catch (err) {
      onError(err);
    } finally {
      setBusyAction(null);
    }
  }

  function renderGuidedActionButton(action: GuidedAction) {
    switch (action.kind) {
      case "repair-harnesses":
        if (!action.auto_fixable) {
          return (
            <button
              type="button"
              className="btn btn-sm"
              disabled={busyAction !== null}
              onClick={() => void handleRepair(null, false)}
            >
              {busyAction === "repair-all-dry" ? "Checking…" : "Preview Doctor"}
            </button>
          );
        }
        return (
          <button
            type="button"
            className="btn btn-sm btn-primary"
            disabled={busyAction !== null}
            onClick={() => void handleRepair(null, true)}
          >
            {busyAction === "repair-all-apply" ? "Repairing…" : "Repair Harnesses"}
          </button>
        );
      case "sync-harnesses":
        if (action.id === "sync-harnesses:initial") {
          return (
            <button
              type="button"
              className="btn btn-sm btn-primary"
              disabled={busyAction !== null}
              onClick={() => void handleSync(null, false)}
            >
              {busyAction === "sync-all-dry" ? "Previewing…" : "Preview Sync"}
            </button>
          );
        }
        return (
          <button
            type="button"
            className="btn btn-sm btn-primary"
            disabled={busyAction !== null}
            onClick={() => void handleSync(null, true)}
          >
            {busyAction === "sync-all-apply" ? "Syncing…" : "Sync Harnesses"}
          </button>
        );
      case "resolve-collision":
      case "tune-description":
      case "generate-eval-task":
        return (
          <button
            type="button"
            className="btn btn-sm btn-primary"
            onClick={() => onNavigate("guidance")}
          >
            Open Evolution Lab →
          </button>
        );
      case "run-eval":
      case "run-route":
        return (
          <button
            type="button"
            className="btn btn-sm btn-primary"
            onClick={() => onNavigate("routing")}
          >
            Open Routing &amp; Evals →
          </button>
        );
      case "deprecate-unused":
        return (
          <button
            type="button"
            className="btn btn-sm btn-primary"
            onClick={() => onNavigate("usage")}
          >
            Review Usage &amp; Prune →
          </button>
        );
      case "fix-check":
      case "inspect-plugin":
        return action.target_asset ? (
          <button
            type="button"
            className="btn btn-sm"
            disabled={busyAction !== null}
            onClick={() => void handleOpenTarget(action.target_asset!)}
          >
            Open Target
          </button>
        ) : (
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => onNavigate("catalogue")}
          >
            Open Catalogue →
          </button>
        );
    }
  }

  return (
    <>
      <section className="cockpit-grid" aria-label="Workspace Health Score Cockpit">
        <div className="card health-cockpit-card">
          <div className="section-header">
            <div>
              <h2 className="section-title">Workspace Health Score</h2>
              <p className="section-subtitle">
                5-pillar diagnostic combining hygiene, harness wiring, token
                budget, eval proof, and transcript utilization.
              </p>
            </div>
            <div className="toolbar-group">
              <button
                type="button"
                className="btn btn-sm"
                disabled={loadingUsageGuide}
                onClick={() => void handleIncludeUsageInScore()}
              >
                {loadingUsageGuide
                  ? "Scanning Usage…"
                  : liveGuide
                    ? "Re-scan Usage Score"
                    : "Include Usage Score"}
              </button>
              <button
                type="button"
                className="btn btn-sm btn-primary"
                onClick={() => onNavigate("guidance")}
              >
                Guidance &amp; Evolution →
              </button>
            </div>
          </div>

          <div className="health-cockpit-body">
            <div className="health-ring-col">
              <div
                className="health-ring-wrap"
                role="img"
                aria-label={`Workspace health score ${activeGuide.health_score} out of 100, Grade ${activeGuide.grade}`}
              >
                <svg className="health-ring-svg" viewBox="0 0 120 120">
                  <circle
                    className="health-ring-track"
                    cx="60"
                    cy="60"
                    r={RING_RADIUS}
                  />
                  <circle
                    className={`health-ring-progress ${scoreTone}`}
                    cx="60"
                    cy="60"
                    r={RING_RADIUS}
                    strokeDasharray={RING_CIRCUMFERENCE}
                    strokeDashoffset={ringOffset}
                  />
                </svg>
                <div className="health-ring-center">
                  <span className="health-ring-score">
                    {activeGuide.health_score}
                  </span>
                  <span className={`badge badge-${scoreTone === "err" ? "err" : scoreTone === "warn" ? "warn" : "ok"}`}>
                    Grade {activeGuide.grade}
                  </span>
                </div>
              </div>

              <div className="health-ring-meta">
                <span className="badge badge-neutral">
                  {activeGuide.active_assets} active asset(s)
                </span>
                <span className="badge badge-neutral mono">
                  {activeGuide.total_tokens} tok
                </span>
                <span
                  className={
                    activeGuide.routing_accuracy !== null
                      ? activeGuide.routing_accuracy >= 0.8
                        ? "badge badge-ok"
                        : "badge badge-warn"
                      : "badge badge-neutral"
                  }
                >
                  {activeGuide.routing_accuracy !== null
                    ? `${Math.round(activeGuide.routing_accuracy * 100)}% route`
                    : "No routes"}
                </span>
              </div>
            </div>

            <div className="pillar-list">
              {activeGuide.pillars.map((pillar) => {
                const maxVal = Math.max(1, pillar.max_score);
                const pct = Math.min(
                  100,
                  Math.round((pillar.score / maxVal) * 100),
                );
                const fillTone =
                  pct >= 80 ? "ok" : pct >= 55 ? "warn" : "err";
                return (
                  <div key={pillar.pillar} className="pillar-row">
                    <div className="pillar-row-head">
                      <span className="pillar-name">{pillar.pillar}</span>
                      <span className="mono pillar-score">
                        {pillar.score} / {pillar.max_score}
                      </span>
                    </div>
                    <div
                      className="budget-track"
                      role="progressbar"
                      aria-valuenow={pillar.score}
                      aria-valuemin={0}
                      aria-valuemax={pillar.max_score}
                      aria-label={`${pillar.pillar} score`}
                    >
                      <div
                        className={`budget-fill ${fillTone}`}
                        style={{ width: `${pct}%` }}
                      />
                    </div>
                    <div className="pillar-summary">{pillar.summary}</div>
                  </div>
                );
              })}
            </div>
          </div>
        </div>

        <div className="card guided-actions-card" aria-label="Guided Next Best Actions">
          <div className="section-header">
            <div>
              <h2 className="section-title">Guided Next Best Actions</h2>
              <p className="section-subtitle">
                Prioritized remediation steps derived from live workspace diagnostics.
              </p>
            </div>
            <span
              className={
                activeGuide.actions.length === 0
                  ? "badge badge-ok"
                  : "badge badge-info"
              }
            >
              {activeGuide.actions.length} action(s)
            </span>
          </div>

          {activeGuide.actions.length === 0 ? (
            <div className="empty-state">
              Workspace is in peak health — no remediation actions queued.
            </div>
          ) : (
            <div className="guided-action-list">
              {activeGuide.actions.map((action) => (
                <article key={action.id} className="guided-action-item">
                  <div className="guided-action-top">
                    <div className="toolbar-group">
                      <span className={PRIORITY_BADGE[action.priority]}>
                        {PRIORITY_LABEL[action.priority]}
                      </span>
                      <span className="badge badge-neutral">{action.pillar}</span>
                      {action.target_asset && (
                        <span className="badge badge-info mono">
                          {action.target_asset}
                        </span>
                      )}
                    </div>
                    {renderGuidedActionButton(action)}
                  </div>

                  <div className="guided-action-title">{action.title}</div>
                  <div className="guided-action-reason">{action.reason}</div>

                  <div className="guided-action-cli">
                    <code className="mono guided-cli-code">
                      {action.cli_command}
                    </code>
                    <button
                      type="button"
                      className="btn btn-sm btn-ghost"
                      onClick={() => void handleCopyCli(action)}
                    >
                      {copiedActionId === action.id ? "Copied" : "Copy CLI"}
                    </button>
                  </div>
                </article>
              ))}
            </div>
          )}
        </div>
      </section>

      <section className="kpi-grid" aria-label="Workspace KPIs">
        <div className="card kpi-card">
          <span className="kpi-label">Validation Checks</span>
          <div className="kpi-value">
            {overview.checks.ok
              ? "Passed"
              : `${overview.checks.problems.length} Problem(s)`}
          </div>
          <div className="kpi-meta">
            <span
              className={
                overview.checks.ok ? "badge badge-ok" : "badge badge-err"
              }
            >
              {overview.checks.assets} assets checked
            </span>
            <span>
              {overview.checks.warnings.length} warn ·{" "}
              {overview.checks.notes.length} note
            </span>
          </div>
        </div>

        <div className="card kpi-card">
          <span className="kpi-label">Standing Context</span>
          <div className="kpi-value">{overview.totalTokens} tok</div>
          <div className="kpi-meta">
            <span>{overview.activeAssets} carried assets</span>
            {budgetLimit !== null ? (
              <span
                className={overBudget ? "badge badge-err" : "badge badge-ok"}
              >
                {overBudget
                  ? `Over limit (${budgetLimit})`
                  : `Limit ${budgetLimit}`}
              </span>
            ) : (
              <span className="badge badge-neutral">No limit</span>
            )}
          </div>
        </div>

        <div className="card kpi-card">
          <span className="kpi-label">Harness Links</span>
          <div className="kpi-value">{healthyHarnesses} / 4 healthy</div>
          <div className="kpi-meta">
            <span
              className={
                totalDriftedOrDangling > 0
                  ? "badge badge-err"
                  : "badge badge-ok"
              }
            >
              {totalDriftedOrDangling} drifted/dangling
            </span>
            <span
              className={
                overview.doctor.hook_enabled
                  ? "badge badge-ok"
                  : "badge badge-warn"
              }
            >
              {overview.doctor.hook_enabled
                ? "Git hook active"
                : "Git hook missing"}
            </span>
          </div>
        </div>

        <div className="card kpi-card">
          <span className="kpi-label">Description Overlaps</span>
          <div className="kpi-value">{overview.collisions.length}</div>
          <div className="kpi-meta">
            <span
              className={
                overview.collisions.length > 0
                  ? "badge badge-warn"
                  : "badge badge-ok"
              }
            >
              {overview.collisions.length > 0
                ? "Collision(s) >= 50%"
                : "No collisions"}
            </span>
          </div>
        </div>
      </section>

      <section className="card" aria-label="Harness link health">
        <div className="section-header">
          <div>
            <h2 className="section-title">Harness Link Health &amp; Sync</h2>
            <p className="section-subtitle">
              Dry-run previews planned link/file actions without touching disk;
              Apply writes changes with timestamped backups.
            </p>
          </div>
          <div className="toolbar-group">
            <select
              className="select"
              aria-label="Sync profile scope"
              value={selectedProfile}
              onChange={(e) => setSelectedProfile(e.target.value)}
              disabled={busyAction !== null}
            >
              <option value="">All active assets</option>
              {overview.profileBudgets.map((pb) => (
                <option key={pb.profile} value={pb.profile}>
                  Profile: {pb.profile}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="btn"
              disabled={busyAction !== null}
              onClick={() => void handleSync(null, false)}
            >
              Preview Sync (Dry-Run)
            </button>
            <button
              type="button"
              className="btn btn-primary"
              disabled={busyAction !== null}
              onClick={() => void handleSync(null, true)}
            >
              Sync All (Apply)
            </button>
            <button
              type="button"
              className="btn"
              disabled={busyAction !== null}
              onClick={() => void handleRepair(null, false)}
            >
              Preview Repair
            </button>
            <button
              type="button"
              className="btn"
              disabled={busyAction !== null}
              onClick={() => void handleRepair(null, true)}
            >
              Repair (Fix + Apply)
            </button>
          </div>
        </div>

        <div className="harness-grid">
          {orderedHarnesses.map((h) => {
            const status = harnessCardStatus(h);
            return (
              <div key={h.target} className="card harness-card">
                <div className="harness-card-head">
                  <span className="harness-name">{h.target}</span>
                  <span className={status.badgeClass}>{status.label}</span>
                </div>
                <div className="harness-metrics">
                  <span className="metric-chip">
                    {h.linked}/{h.expected} linked
                  </span>
                  {h.missing > 0 && (
                    <span className="metric-chip metric-chip-warn">
                      {h.missing} missing
                    </span>
                  )}
                  {h.dangling > 0 && (
                    <span className="metric-chip metric-chip-err">
                      {h.dangling} dangling
                    </span>
                  )}
                  {h.drifted > 0 && (
                    <span className="metric-chip metric-chip-err">
                      {h.drifted} drifted
                    </span>
                  )}
                  {h.copy > 0 && (
                    <span className="metric-chip metric-chip-warn">
                      {h.copy} copy
                    </span>
                  )}
                  {h.foreign > 0 && (
                    <span className="metric-chip metric-chip-warn">
                      {h.foreign} foreign
                    </span>
                  )}
                  {h.orphan > 0 && (
                    <span className="metric-chip metric-chip-warn">
                      {h.orphan} orphan
                    </span>
                  )}
                </div>
                <div className="harness-card-actions">
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busyAction !== null}
                    onClick={() => void handleSync(h.target, false)}
                  >
                    Preview
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busyAction !== null}
                    onClick={() => void handleSync(h.target, true)}
                  >
                    Sync
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busyAction !== null}
                    onClick={() => void handleRepair(h.target, true)}
                  >
                    Repair
                  </button>
                </div>
              </div>
            );
          })}
        </div>

        {(overview.doctor.errors.length > 0 ||
          overview.doctor.warnings.length > 0) && (
          <div style={{ marginTop: 14 }} className="finding-list">
            {overview.doctor.errors.map((msg, idx) => (
              <div key={`doc-err-${idx}`} className="finding-row">
                <span className="badge badge-err">DOCTOR ERROR</span>
                <span className="finding-msg">{msg}</span>
              </div>
            ))}
            {overview.doctor.warnings.map((msg, idx) => (
              <div key={`doc-warn-${idx}`} className="finding-row">
                <span className="badge badge-warn">DOCTOR WARN</span>
                <span className="finding-msg">{msg}</span>
              </div>
            ))}
          </div>
        )}
      </section>

      {actionOutput && (
        <section className="card" aria-label="Sync or repair action output">
          <div className="section-header">
            <div className="toolbar-group">
              <h2 className="section-title">{actionOutput.label}</h2>
              {actionOutput.kind === "sync" && syncSummary && (
                <span
                  className={
                    syncSummary.mode === "applied"
                      ? "badge badge-ok"
                      : "badge badge-info"
                  }
                >
                  {syncSummary.mode === "applied"
                    ? `${syncSummary.applied} applied · ${syncSummary.skipped} skipped`
                    : `${syncSummary.planned} planned · ${syncSummary.skipped} skipped`}
                </span>
              )}
              {actionOutput.kind === "repair" && (
                <span
                  className={
                    actionOutput.report.repairs.some((r) => r.applied)
                      ? "badge badge-ok"
                      : "badge badge-info"
                  }
                >
                  {actionOutput.report.repairs.length} repair item(s)
                </span>
              )}
            </div>
            <div className="toolbar-group">
              {actionOutput.kind === "sync" &&
                syncSummary &&
                syncSummary.skipped > 0 && (
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => setShowSkipped((prev) => !prev)}
                  >
                    {showSkipped
                      ? "Hide skipped"
                      : `Show skipped (${syncSummary.skipped})`}
                  </button>
                )}
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                onClick={() => setActionOutput(null)}
              >
                Dismiss
              </button>
            </div>
          </div>

          {actionOutput.kind === "sync" && syncSummary && (
            <>
              {actionOutput.report.warnings.map((warn, idx) => (
                <div
                  key={`sync-warn-${idx}`}
                  className="banner banner-warn"
                  style={{ marginBottom: 8 }}
                >
                  <span className="banner-message">{warn}</span>
                </div>
              ))}
              {(() => {
                const rows = showSkipped
                  ? actionOutput.report.actions
                  : syncSummary.actionable;
                if (rows.length === 0) {
                  return (
                    <div className="empty-state">
                      All {syncSummary.total} checked target action(s) are
                      already up to date (skipped).
                    </div>
                  );
                }
                return (
                  <table className="action-table">
                    <thead>
                      <tr>
                        <th>Harness</th>
                        <th>Asset</th>
                        <th>Action</th>
                        <th>State</th>
                        <th>Backup</th>
                      </tr>
                    </thead>
                    <tbody>
                      {rows.map((item, idx) => (
                        <tr key={`${item.harness}-${item.asset}-${idx}`}>
                          <td>{item.harness}</td>
                          <td className="mono">{item.asset}</td>
                          <td>{item.action}</td>
                          <td>
                            <span
                              className={
                                item.applied
                                  ? "badge badge-ok"
                                  : item.action.startsWith("skip")
                                    ? "badge badge-neutral"
                                    : "badge badge-info"
                              }
                            >
                              {item.applied
                                ? "applied"
                                : item.action.startsWith("skip")
                                  ? "skipped"
                                  : "planned"}
                            </span>
                          </td>
                          <td className="mono">{item.backup ?? "—"}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                );
              })()}
              {actionOutput.report.skipped.length > 0 && (
                <p className="section-subtitle" style={{ marginTop: 10 }}>
                  Skipped by target filter:{" "}
                  {actionOutput.report.skipped.join(" · ")}
                </p>
              )}
            </>
          )}

          {actionOutput.kind === "repair" && (
            <>
              {actionOutput.report.errors.map((errMsg, idx) => (
                <div
                  key={`rep-err-${idx}`}
                  className="banner banner-error"
                  style={{ marginBottom: 8 }}
                >
                  <span className="banner-message">{errMsg}</span>
                </div>
              ))}
              {actionOutput.report.warnings.map((warn, idx) => (
                <div
                  key={`rep-warn-${idx}`}
                  className="banner banner-warn"
                  style={{ marginBottom: 8 }}
                >
                  <span className="banner-message">{warn}</span>
                </div>
              ))}
              {actionOutput.report.repairs.length === 0 ? (
                <div className="empty-state">
                  No mechanical repairs needed.
                </div>
              ) : (
                <table className="action-table">
                  <thead>
                    <tr>
                      <th>Harness</th>
                      <th>Asset</th>
                      <th>Action</th>
                      <th>State</th>
                      <th>Backup</th>
                    </tr>
                  </thead>
                  <tbody>
                    {actionOutput.report.repairs.map((item, idx) => (
                      <tr key={`${item.harness}-${item.asset}-${idx}`}>
                        <td>{item.harness}</td>
                        <td className="mono">{item.asset}</td>
                        <td>{item.action}</td>
                        <td>
                          <span
                            className={
                              item.applied
                                ? "badge badge-ok"
                                : "badge badge-info"
                            }
                          >
                            {item.applied ? "applied" : "planned"}
                          </span>
                        </td>
                        <td className="mono">{item.backup ?? "—"}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </>
          )}
        </section>
      )}

      <section className="card" aria-label="Check findings">
        <div className="section-header">
          <div>
            <h2 className="section-title">Validation Findings</h2>
            <p className="section-subtitle">
              Ranked by severity: problems first, then warnings and notes.
            </p>
          </div>
          <div className="filter-pills">
            {(
              [
                ["all", `All (${rankedFindings.length})`],
                ["problem", `Problems (${overview.checks.problems.length})`],
                ["warning", `Warnings (${overview.checks.warnings.length})`],
                ["note", `Notes (${overview.checks.notes.length})`],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                className={`btn btn-sm ${severityFilter === key ? "btn-primary" : ""}`}
                onClick={() => setSeverityFilter(key)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        {visibleFindings.length === 0 ? (
          <div className="empty-state">
            {rankedFindings.length === 0
              ? "All workspace validation checks passed with no findings."
              : "No findings match the selected severity filter."}
          </div>
        ) : (
          <div className="finding-list">
            {visibleFindings.map((finding, idx) => (
              <div
                key={`${finding.rule}-${finding.severity}-${idx}`}
                className="finding-row"
              >
                <span className={SEVERITY_BADGE[finding.severity]}>
                  {finding.severity.toUpperCase()}
                </span>
                <span className="finding-rule">{finding.rule}</span>
                <span className="finding-msg">{finding.message}</span>
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="two-col-grid">
        <div className="card" aria-label="Profile context budgets">
          <div className="section-header">
            <div>
              <h2 className="section-title">Profile Context Budgets</h2>
              <p className="section-subtitle">
                {budgetLimit !== null
                  ? `Comparing standing description tokens against ${budgetLimit} token budgetLimit.`
                  : "No budgetLimit configured in desktop settings."}
              </p>
            </div>
          </div>

          {overview.profileBudgets.length === 0 ? (
            <div className="empty-state">
              No profiles found under profiles/*.json.
            </div>
          ) : (
            <div className="budget-list">
              {overview.profileBudgets.map((pb) => {
                const pct = Math.min(
                  100,
                  Math.round((pb.tokens / maxProfileTokens) * 100),
                );
                const isOver = budgetLimit !== null && pb.tokens > budgetLimit;
                const isNear =
                  budgetLimit !== null &&
                  !isOver &&
                  pb.tokens >= budgetLimit * 0.8;
                const fillClass = isOver
                  ? "budget-fill err"
                  : isNear
                    ? "budget-fill warn"
                    : "budget-fill";
                return (
                  <div key={pb.profile} className="budget-row">
                    <div className="budget-row-head">
                      <span>
                        <strong>{pb.profile}</strong>{" "}
                        <span style={{ color: "var(--text-muted)" }}>
                          ({pb.assets} assets)
                        </span>
                      </span>
                      <span className="mono">
                        {pb.tokens}
                        {budgetLimit !== null ? ` / ${budgetLimit}` : ""} tok
                        {isOver ? " · OVER" : ""}
                      </span>
                    </div>
                    <div
                      className="budget-track"
                      role="progressbar"
                      aria-valuenow={pb.tokens}
                      aria-valuemin={0}
                      aria-valuemax={Math.max(
                        pb.tokens,
                        budgetLimit ?? maxProfileTokens,
                      )}
                      aria-label={`${pb.profile} token budget`}
                    >
                      <div
                        className={fillClass}
                        style={{ width: `${pct}%` }}
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        <div className="card" aria-label="Description collisions">
          <div className="section-header">
            <div>
              <h2 className="section-title">Description Collisions</h2>
              <p className="section-subtitle">
                Active assets whose descriptions overlap at &ge; 50% Jaccard
                similarity.
              </p>
            </div>
            <span
              className={
                overview.collisions.length > 0
                  ? "badge badge-warn"
                  : "badge badge-ok"
              }
            >
              {overview.collisions.length} pair(s)
            </span>
          </div>

          {overview.collisions.length === 0 ? (
            <div className="empty-state">
              No description collisions detected among active assets.
            </div>
          ) : (
            <div className="collision-list">
              {overview.collisions.map((c) => (
                <div key={`${c.a}::${c.b}`} className="finding-row">
                  <span className="badge badge-warn">
                    {Math.round(c.similarity * 100)}%
                  </span>
                  <span className="finding-msg mono">
                    {c.a} &harr; {c.b}
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>
      </section>
    </>
  );
}
