import { formatErrorMessage, type ConfusionPair, type PruneCard } from "../api";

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
