import {
  formatErrorMessage,
  type AuditFinding,
  type AuditSeverity,
  type ConfusionPair,
  type OverviewDto,
  type ProposalMetrics,
  type ProviderKind,
  type PruneCard,
  type SyncMode,
} from "../api";

export interface OllamaErrorInfo {
  headline: string;
  hint: string;
  raw: string;
}

export interface GroupedPruneCards {
  deprecate: PruneCard[];
  narrow: PruneCard[];
  keep: PruneCard[];
}

export interface PruneScanParams {
  days: number;
  staleDays: number;
}

function extractPulledModelName(raw: string): string | null {
  const quoted = raw.match(/model\s+"([^"]+)"/i);
  if (quoted?.[1]) {
    return quoted[1];
  }
  const pullCmd = raw.match(/ollama\s+pull\s+([^\s)]+)/i);
  if (pullCmd?.[1] && pullCmd[1] !== "<model>") {
    return pullCmd[1];
  }
  return null;
}

export function formatOllamaError(err: unknown): OllamaErrorInfo {
  const raw = formatErrorMessage(err) || "Unknown Ollama error";
  const lower = raw.toLowerCase();

  if (
    lower.includes("not pulled") ||
    lower.includes("404") ||
    lower.includes("model") && lower.includes("not found")
  ) {
    const modelName = extractPulledModelName(raw) ?? "<model>";
    return {
      headline: "Ollama model is not pulled locally",
      hint: `Pull the model first with: ollama pull ${modelName}`,
      raw,
    };
  }

  if (
    lower.includes("cannot reach") ||
    lower.includes("unreachable") ||
    lower.includes("connection refused") ||
    lower.includes("econnrefused") ||
    lower.includes("failed to connect") ||
    lower.includes("dns") ||
    lower.includes("ollama serve")
  ) {
    return {
      headline: "Ollama is unreachable",
      hint: "Start the local Ollama daemon with: ollama serve, then click Retry.",
      raw,
    };
  }

  return {
    headline: "Ollama request failed",
    hint: "Verify that Ollama is running (ollama serve) and the selected model is pulled (ollama pull <model>).",
    raw,
  };
}

export function formatProviderError(
  err: unknown,
  provider: ProviderKind = "ollama",
): OllamaErrorInfo {
  if (provider === "ollama") {
    return formatOllamaError(err);
  }
  const raw = formatErrorMessage(err) || "OpenAI-compatible provider request failed";
  const lower = raw.toLowerCase();

  if (lower.includes("401") || lower.includes("403") || lower.includes("authentication")) {
    return {
      headline: "OpenAI-compatible API authentication failed",
      hint: "Set PERAC_API_KEY (or OPENAI_API_KEY) and verify your provider API URL in Settings.",
      raw,
    };
  }

  if (lower.includes("404") || (lower.includes("model") && lower.includes("not found"))) {
    const modelName = extractPulledModelName(raw) ?? "<model>";
    return {
      headline: "Model not found on OpenAI-compatible endpoint",
      hint: `Ensure model "${modelName}" is loaded in LM Studio, llama.cpp, or your configured API.`,
      raw,
    };
  }

  if (
    lower.includes("cannot reach") ||
    lower.includes("unreachable") ||
    lower.includes("connection refused") ||
    lower.includes("econnrefused") ||
    lower.includes("failed to connect")
  ) {
    return {
      headline: "OpenAI-compatible endpoint is unreachable",
      hint: "Start your local server (e.g. LM Studio / llama.cpp) or update the API URL and retry.",
      raw,
    };
  }

  return {
    headline: "OpenAI-compatible provider request failed",
    hint: "Verify the API endpoint URL, loaded model ID, and network/API key settings.",
    raw,
  };
}

export type CommandItemCategory = "view" | "asset" | "plugin" | "action";

export interface CommandItem {
  id: string;
  category: CommandItemCategory;
  title: string;
  subtitle?: string;
  keywords?: string;
  badge?: string;
}

export function filterCommandItems<T extends CommandItem>(
  items: readonly T[],
  query: string,
): T[] {
  const norm = query.trim().toLowerCase();
  if (!norm) {
    return [...items];
  }
  const tokens = norm.split(/\s+/).filter(Boolean);
  const scored: { item: T; rank: number; idx: number }[] = [];

  for (let idx = 0; idx < items.length; idx += 1) {
    const item = items[idx];
    const haystack = [
      item.title,
      item.subtitle ?? "",
      item.keywords ?? "",
      item.category,
      item.badge ?? "",
    ]
      .join(" ")
      .toLowerCase();

    if (!tokens.every((tok) => haystack.includes(tok))) {
      continue;
    }

    const titleLower = item.title.toLowerCase();
    const rank =
      titleLower === norm
        ? 0
        : titleLower.startsWith(norm)
          ? 1
          : titleLower.includes(norm)
            ? 2
            : 3;

    scored.push({ item, rank, idx });
  }

  scored.sort((a, b) => a.rank - b.rank || a.idx - b.idx);
  return scored.map((entry) => entry.item);
}

export function parseStaleDaysDraft(draft: string): number | null {
  const trimmed = draft.trim();
  if (!/^\d+$/.test(trimmed)) {
    return null;
  }
  const parsed = Number.parseInt(trimmed, 10);
  if (!Number.isSafeInteger(parsed) || parsed < 1 || parsed > 3650) {
    return null;
  }
  return parsed;
}

export type HealthScoreTone = "ok" | "warn" | "err";

export function healthScoreTone(score: number): HealthScoreTone {
  if (!Number.isFinite(score)) {
    return "err";
  }
  if (score >= 80) {
    return "ok";
  }
  if (score >= 55) {
    return "warn";
  }
  return "err";
}

export interface ProposalDeltaSummary {
  accuracyText: string;
  collisionsText: string;
  accuracyDeltaPct: number | null;
  collisionDelta: number;
}

export function formatProposalDelta(
  metrics: ProposalMetrics,
): ProposalDeltaSummary {
  let accuracyText: string;
  let accuracyDeltaPct: number | null = null;

  if (metrics.before_accuracy === null && metrics.after_accuracy === null) {
    accuracyText = "Accuracy: N/A";
  } else if (metrics.before_accuracy === null && metrics.after_accuracy !== null) {
    const afterPct = Math.round(metrics.after_accuracy * 100);
    accuracyText = `Accuracy: N/A → ${afterPct}%`;
  } else if (metrics.before_accuracy !== null && metrics.after_accuracy === null) {
    const beforePct = Math.round(metrics.before_accuracy * 100);
    accuracyText = `Accuracy: ${beforePct}% → N/A`;
  } else {
    const beforePct = Math.round((metrics.before_accuracy ?? 0) * 100);
    const afterPct = Math.round((metrics.after_accuracy ?? 0) * 100);
    accuracyDeltaPct = afterPct - beforePct;
    if (accuracyDeltaPct > 0) {
      accuracyText = `Accuracy: ${beforePct}% → ${afterPct}% (+${accuracyDeltaPct}%)`;
    } else if (accuracyDeltaPct < 0) {
      accuracyText = `Accuracy: ${beforePct}% → ${afterPct}% (${accuracyDeltaPct}%)`;
    } else {
      accuracyText = `Accuracy: ${afterPct}% (no change)`;
    }
  }

  const collisionDelta = metrics.after_collisions - metrics.before_collisions;
  const collisionsText =
    collisionDelta < 0
      ? `Collisions: ${metrics.before_collisions} → ${metrics.after_collisions} (${collisionDelta})`
      : collisionDelta > 0
        ? `Collisions: ${metrics.before_collisions} → ${metrics.after_collisions} (+${collisionDelta})`
        : `Collisions: ${metrics.after_collisions} (unchanged)`;

  return {
    accuracyText,
    collisionsText,
    accuracyDeltaPct,
    collisionDelta,
  };
}

export function sortConfusionPairs(
  pairs: readonly ConfusionPair[],
): ConfusionPair[] {
  return [...pairs].sort((a, b) => {
    if (b.count !== a.count) {
      return b.count - a.count;
    }
    return a.pair < b.pair ? -1 : a.pair > b.pair ? 1 : 0;
  });
}

export function groupPruneCards(
  cards: readonly PruneCard[],
): GroupedPruneCards {
  const deprecate: PruneCard[] = [];
  const narrow: PruneCard[] = [];
  const keep: PruneCard[] = [];

  for (const card of cards) {
    if (card.verdict === "deprecate") {
      deprecate.push(card);
    } else if (card.verdict === "narrow") {
      narrow.push(card);
    } else {
      keep.push(card);
    }
  }

  return { deprecate, narrow, keep };
}

export function countActionableDeprecations(
  cards: readonly PruneCard[],
): number {
  return cards.filter(
    (card) => card.verdict === "deprecate" && card.status !== "deprecated",
  ).length;
}

export function isPruneScanStale(
  current: PruneScanParams,
  scanned: PruneScanParams | null,
): boolean {
  if (!scanned) {
    return true;
  }
  return (
    current.days !== scanned.days || current.staleDays !== scanned.staleDays
  );
}

export function formatUtcDay(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) {
    return "—";
  }
  return new Date(ms).toISOString().slice(0, 10);
}

export type ScaffoldableAssetType = "skill" | "agent" | "plugin";

/**
 * Updates the `+ New Asset` modal description when switching asset types so plugins
 * do not keep the `"Use when "` placeholder prefix, while skills and agents restore it
 * when the field is blank.
 */
export function nextNewAssetDescription(
  currentDescription: string,
  nextAssetType: ScaffoldableAssetType,
): string {
  if (nextAssetType === "plugin" && currentDescription === "Use when ") {
    return "";
  }
  if (
    (nextAssetType === "skill" || nextAssetType === "agent") &&
    currentDescription.trim() === ""
  ) {
    return "Use when ";
  }
  return currentDescription;
}

export interface SingleFlightRunner<TArg = void> {
  trigger: (arg?: TArg) => Promise<void>;
  isInFlight: () => boolean;
}

/**
 * Coalesces overlapping async refresh triggers so at most one execution runs at a time,
 * scheduling one trailing catch-up pass when re-triggered while already in flight.
 */
export function createSingleFlightRunner<TArg = void>(
  task: (arg?: TArg) => Promise<void>,
  canRun: () => boolean = () => true,
): SingleFlightRunner<TArg> {
  let activePromise: Promise<void> | null = null;
  let inFlight = false;
  let queued = false;
  let queuedArg: TArg | undefined;

  return {
    isInFlight: () => inFlight,
    trigger: (arg?: TArg) => {
      if (!canRun()) {
        return Promise.resolve();
      }
      if (inFlight) {
        queued = true;
        if (arg !== undefined) {
          queuedArg = arg;
        }
        return activePromise ?? Promise.resolve();
      }

      inFlight = true;
      const run = (async () => {
        let currentArg = arg;
        try {
          while (canRun()) {
            queued = false;
            queuedArg = undefined;
            await task(currentArg);
            if (!queued) {
              break;
            }
            currentArg = queuedArg;
          }
        } finally {
          queued = false;
          queuedArg = undefined;
          inFlight = false;
          activePromise = null;
        }
      })();
      activePromise = run;
      return run;
    },
  };
}

const AUDIT_SEVERITY_RANK: Record<AuditSeverity, number> = {
  critical: 0,
  high: 1,
  medium: 2,
  low: 3,
};

/**
 * Builds an inline SVG path string (`M... L...`) for a numeric trend series.
 * Returns `""` when fewer than 2 finite points exist or dimensions are non-positive.
 */
export function buildSparklinePath(
  values: readonly number[],
  width: number,
  height: number,
): string {
  if (
    !Number.isFinite(width) ||
    !Number.isFinite(height) ||
    width <= 0 ||
    height <= 0 ||
    values.length < 2 ||
    values.some((v) => !Number.isFinite(v))
  ) {
    return "";
  }

  const padX = Math.min(2, width * 0.05);
  const padY = Math.min(2, height * 0.1);
  const innerW = Math.max(0, width - padX * 2);
  const innerH = Math.max(0, height - padY * 2);

  let min = values[0];
  let max = values[0];
  for (let i = 1; i < values.length; i += 1) {
    if (values[i] < min) min = values[i];
    if (values[i] > max) max = values[i];
  }
  const span = max - min;
  const round2 = (n: number) => Number(n.toFixed(2));

  return values
    .map((val, idx) => {
      const x =
        values.length === 1
          ? width / 2
          : padX + (idx / (values.length - 1)) * innerW;
      const y =
        span === 0
          ? height / 2
          : padY + (1 - (val - min) / span) * innerH;
      return `${idx === 0 ? "M" : "L"}${round2(x)},${round2(y)}`;
    })
    .join(" ");
}

/**
 * Sorts security audit findings from highest severity (`critical`) to lowest (`low`),
 * ordering non-waived findings ahead of waived ones without mutating the input array.
 */
export function sortAuditFindingsBySeverity(
  findings: readonly AuditFinding[],
): AuditFinding[] {
  return [...findings].sort((a, b) => {
    const sevDiff =
      AUDIT_SEVERITY_RANK[a.severity] - AUDIT_SEVERITY_RANK[b.severity];
    if (sevDiff !== 0) return sevDiff;

    const waivedDiff = Number(a.waived) - Number(b.waived);
    if (waivedDiff !== 0) return waivedDiff;

    const pathCmp = a.path.localeCompare(b.path);
    if (pathCmp !== 0) return pathCmp;

    return a.rule_id.localeCompare(b.rule_id);
  });
}

export interface TokenSavingsSummary {
  savedTokens: number;
  savingsPct: number;
  label: string;
}

/**
 * Formats standing context token savings when switching between Full and Lazy sync mode.
 */
export function formatTokenSavings(
  totalTokens: number,
  lazyTokens: number,
): TokenSavingsSummary {
  const total = Math.max(
    0,
    Math.round(Number.isFinite(totalTokens) ? totalTokens : 0),
  );
  const lazy = Math.max(
    0,
    Math.round(Number.isFinite(lazyTokens) ? lazyTokens : 0),
  );
  const savedTokens = Math.max(0, total - lazy);
  const savingsPct =
    total > 0 && savedTokens > 0
      ? Math.round((savedTokens / total) * 100)
      : 0;
  const label =
    savedTokens > 0
      ? `${total} → ${lazy} tok (-${savingsPct}%)`
      : `${total} → ${lazy} tok (0%)`;
  return { savedTokens, savingsPct, label };
}

/**
 * Maps a security Trust grade (`A`–`F`) or numeric score (`0`–`100`) into UI tone tokens.
 */
export function trustGradeTone(
  gradeOrScore: string | number,
): HealthScoreTone {
  if (typeof gradeOrScore === "string") {
    const grade = gradeOrScore.trim().toUpperCase();
    if (grade === "A" || grade === "B") return "ok";
    if (grade === "C") return "warn";
    return "err";
  }
  if (!Number.isFinite(gradeOrScore)) {
    return "err";
  }
  if (gradeOrScore >= 80) return "ok";
  if (gradeOrScore >= 70) return "warn";
  return "err";
}

export interface OverviewSyncModeState {
  syncMode: SyncMode;
  workspacePath: string | null;
  userToggled: boolean;
}

/**
 * Resolves the Overview syncMode selection across overview/watcher refreshes.
 * Preserves user-initiated toggles on the same workspace and resets to the
 * inferred workspace default when switching workspaces or before any toggle.
 */
export function resolveOverviewSyncMode(
  prev: OverviewSyncModeState,
  overview: Pick<OverviewDto, "workspacePath" | "doctor"> | null,
): OverviewSyncModeState {
  if (!overview) {
    return {
      syncMode: prev.syncMode,
      workspacePath: null,
      userToggled: false,
    };
  }

  const workspaceChanged = prev.workspacePath !== overview.workspacePath;
  if (!workspaceChanged && prev.userToggled) {
    return prev;
  }

  const present = overview.doctor.per_harness.filter((h) => h.present);
  const inferred: SyncMode =
    present.length > 0 && present.every((h) => h.sync_mode === "lazy")
      ? "lazy"
      : "full";

  return {
    syncMode: inferred,
    workspacePath: overview.workspacePath,
    userToggled: false,
  };
}
