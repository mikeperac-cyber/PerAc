import { useCallback, useEffect, useMemo, useState } from "react";
import {
  listEvalSuite,
  listOllamaModels,
  openInEditor,
  overrideEvalVerdict,
  runEval,
  runRoute,
  type EvalRunResult,
  type EvalSuiteDto,
  type EvalVerdict,
  type RouteReport,
} from "../api";
import {
  formatOllamaError,
  sortConfusionPairs,
  type OllamaErrorInfo,
} from "./viewHelpers";

interface RoutingEvalsProps {
  ollamaUrl: string;
  onError: (err: unknown) => void;
}

type OllamaState =
  | { kind: "checking" }
  | { kind: "online"; models: string[] }
  | { kind: "offline"; error: OllamaErrorInfo };

const VERDICT_BADGE: Record<EvalVerdict, string> = {
  keep: "badge badge-ok",
  narrow: "badge badge-warn",
  remove: "badge badge-err",
};

const OVERRIDE_VERDICTS: readonly EvalVerdict[] = ["keep", "narrow", "remove"];

export function RoutingEvalsView({ ollamaUrl, onError }: RoutingEvalsProps) {
  const [suite, setSuite] = useState<EvalSuiteDto | null>(null);
  const [loadingSuite, setLoadingSuite] = useState(true);

  const [ollamaState, setOllamaState] = useState<OllamaState>({
    kind: "checking",
  });
  const [selectedModel, setSelectedModel] = useState("");
  const [selectedJudge, setSelectedJudge] = useState("");

  const [runningRoute, setRunningRoute] = useState<"lexical" | "ollama" | null>(
    null,
  );
  const [routeReport, setRouteReport] = useState<RouteReport | null>(null);

  const [runningEvalTask, setRunningEvalTask] = useState<string | null>(null);
  const [lastEvalRun, setLastEvalRun] = useState<EvalRunResult | null>(null);
  const [lastEvalOverride, setLastEvalOverride] = useState<EvalVerdict | null>(
    null,
  );

  const [ollamaActionError, setOllamaActionError] =
    useState<OllamaErrorInfo | null>(null);
  const [overridingKey, setOverridingKey] = useState<string | null>(null);
  const [openingFile, setOpeningFile] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const refreshModels = useCallback(async () => {
    setOllamaState({ kind: "checking" });
    setOllamaActionError(null);
    try {
      const models = await listOllamaModels();
      setOllamaState({ kind: "online", models });
      setSelectedModel((prev) =>
        prev && models.includes(prev) ? prev : (models[0] ?? ""),
      );
      setSelectedJudge((prev) =>
        prev && models.includes(prev) ? prev : "",
      );
    } catch (err) {
      setOllamaState({
        kind: "offline",
        error: formatOllamaError(err),
      });
    }
  }, []);

  const refreshSuite = useCallback(async () => {
    setLoadingSuite(true);
    try {
      const data = await listEvalSuite();
      setSuite(data);
    } catch (err) {
      onError(err);
    } finally {
      setLoadingSuite(false);
    }
  }, [onError]);

  useEffect(() => {
    void refreshSuite();
    void refreshModels();
  }, [refreshSuite, refreshModels]);

  const models =
    ollamaState.kind === "online" ? ollamaState.models : ([] as string[]);
  const ollamaReady = ollamaState.kind === "online" && models.length > 0;
  const anyModelBusy =
    runningRoute !== null || runningEvalTask !== null;

  const failedRouteCases = useMemo(
    () => (routeReport ? routeReport.results.filter((r) => !r.ok) : []),
    [routeReport],
  );

  const sortedConfusions = useMemo(
    () => (routeReport ? sortConfusionPairs(routeReport.confusions) : []),
    [routeReport],
  );

  async function handleRunLexicalRoute() {
    if (runningRoute !== null) {
      return;
    }
    setRunningRoute("lexical");
    setOllamaActionError(null);
    try {
      const report = await runRoute({ model: null });
      setRouteReport(report);
    } catch (err) {
      onError(err);
    } finally {
      setRunningRoute(null);
    }
  }

  async function handleRunOllamaRoute() {
    if (!selectedModel || anyModelBusy) {
      return;
    }
    setRunningRoute("ollama");
    setOllamaActionError(null);
    try {
      const report = await runRoute({ model: selectedModel, timeoutSecs: 45 });
      setRouteReport(report);
    } catch (err) {
      setOllamaActionError(formatOllamaError(err));
    } finally {
      setRunningRoute(null);
    }
  }

  async function handleRunEval(taskName: string) {
    if (!selectedModel || anyModelBusy) {
      return;
    }
    setRunningEvalTask(taskName);
    setOllamaActionError(null);
    setNotice(null);
    try {
      const res = await runEval({
        taskName,
        model: selectedModel,
        judge: selectedJudge || null,
        timeoutSecs: 120,
      });
      setLastEvalRun(res);
      setLastEvalOverride(null);
      setNotice(
        `Completed eval "${res.task}" — verdict: ${res.judge.verdict} (saved to ${res.result_file}).`,
      );
      await refreshSuite();
    } catch (err) {
      setOllamaActionError(formatOllamaError(err));
    } finally {
      setRunningEvalTask(null);
    }
  }

  async function handleOverrideVerdict(
    resultFile: string,
    verdict: EvalVerdict,
    isCurrentRun = false,
  ) {
    const key = `${resultFile}:${verdict}`;
    setOverridingKey(key);
    try {
      const updatedRel = await overrideEvalVerdict({
        resultFile,
        verdict,
      });
      if (isCurrentRun) {
        setLastEvalOverride(verdict);
      }
      setNotice(`Applied human verdict override "${verdict}" to ${updatedRel}.`);
      await refreshSuite();
    } catch (err) {
      onError(err);
    } finally {
      setOverridingKey(null);
    }
  }

  async function handleOpenFile(relPath: string) {
    setOpeningFile(relPath);
    try {
      await openInEditor(relPath);
    } catch (err) {
      onError(err);
    } finally {
      setOpeningFile(null);
    }
  }

  const accuracyPct = routeReport
    ? Math.round(routeReport.accuracy * 100)
    : null;

  return (
    <>
      <section className="card" aria-label="Ollama model controls">
        <div className="section-header">
          <div>
            <div className="toolbar-group">
              <h2 className="section-title">Local Ollama Provider</h2>
              {ollamaState.kind === "checking" && (
                <span className="badge badge-neutral">Checking…</span>
              )}
              {ollamaState.kind === "online" && (
                <span className="badge badge-ok">
                  <span className="health-dot" />
                  Online ({models.length} model{models.length === 1 ? "" : "s"})
                </span>
              )}
              {ollamaState.kind === "offline" && (
                <span className="badge badge-err">
                  <span className="health-dot" />
                  Offline
                </span>
              )}
            </div>
            <p className="section-subtitle">
              Endpoint: <span className="mono">{ollamaUrl}</span> · Lexical
              routing works offline even when Ollama is stopped.
            </p>
          </div>

          <div className="toolbar-group">
            <label className="control-label" htmlFor="ollama-model-select">
              Model
            </label>
            <select
              id="ollama-model-select"
              className="select"
              value={selectedModel}
              disabled={!ollamaReady || anyModelBusy}
              onChange={(e) => setSelectedModel(e.target.value)}
            >
              {models.length === 0 ? (
                <option value="">No models available</option>
              ) : (
                models.map((m) => (
                  <option key={m} value={m}>
                    {m}
                  </option>
                ))
              )}
            </select>

            <label className="control-label" htmlFor="ollama-judge-select">
              Judge
            </label>
            <select
              id="ollama-judge-select"
              className="select"
              value={selectedJudge}
              disabled={!ollamaReady || anyModelBusy}
              onChange={(e) => setSelectedJudge(e.target.value)}
            >
              <option value="">
                {selectedModel
                  ? `Same as model (${selectedModel})`
                  : "Same as model"}
              </option>
              {models.map((m) => (
                <option key={m} value={m}>
                  {m}
                </option>
              ))}
            </select>

            <button
              type="button"
              className="btn"
              disabled={ollamaState.kind === "checking" || anyModelBusy}
              onClick={() => void refreshModels()}
            >
              {ollamaState.kind === "checking"
                ? "Refreshing…"
                : "Refresh Models"}
            </button>
          </div>
        </div>

        {ollamaState.kind === "offline" && (
          <div className="banner banner-warn ollama-banner" role="status">
            <div className="ollama-banner-body">
              <strong>
                Ollama offline — {ollamaState.error.headline}
              </strong>
              <span>{ollamaState.error.hint}</span>
              <span className="mono ollama-raw">{ollamaState.error.raw}</span>
            </div>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => void refreshModels()}
            >
              Retry
            </button>
          </div>
        )}

        {ollamaState.kind === "online" && models.length === 0 && (
          <div className="banner banner-warn ollama-banner" role="status">
            <div className="ollama-banner-body">
              <strong>Ollama online, but no models are pulled</strong>
              <span>
                Pull a local model first, for example:{" "}
                <code className="mono">ollama pull qwen2.5:7b</code>, then click
                Retry.
              </span>
            </div>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => void refreshModels()}
            >
              Retry
            </button>
          </div>
        )}

        {ollamaActionError && (
          <div
            className="banner banner-error ollama-banner"
            style={{ marginTop: 10 }}
            role="alert"
          >
            <div className="ollama-banner-body">
              <strong>{ollamaActionError.headline}</strong>
              <span>{ollamaActionError.hint}</span>
              <span className="mono ollama-raw">{ollamaActionError.raw}</span>
            </div>
            <div className="toolbar-group">
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => void refreshModels()}
              >
                Retry
              </button>
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                onClick={() => setOllamaActionError(null)}
              >
                Dismiss
              </button>
            </div>
          </div>
        )}

        {notice && (
          <div className="banner banner-success" style={{ marginTop: 10 }}>
            <span className="banner-message">{notice}</span>
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              onClick={() => setNotice(null)}
            >
              Dismiss
            </button>
          </div>
        )}
      </section>

      <section className="card" aria-label="Routing accuracy">
        <div className="section-header">
          <div>
            <h2 className="section-title">Routing Accuracy</h2>
            <p className="section-subtitle">
              {loadingSuite
                ? "Loading routing cases…"
                : `${suite?.routeCases.length ?? 0} routing case(s) loaded from evals/routing.jsonl.`}
            </p>
          </div>
          <div className="toolbar-group">
            <button
              type="button"
              className="btn"
              disabled={
                anyModelBusy ||
                loadingSuite ||
                (suite?.routeCases.length ?? 0) === 0 ||
                (suite?.routeProblems.length ?? 0) > 0
              }
              onClick={() => void handleRunLexicalRoute()}
            >
              {runningRoute === "lexical"
                ? "Running Lexical Route…"
                : "Run Lexical Route"}
            </button>
            <button
              type="button"
              className="btn btn-primary"
              disabled={
                !ollamaReady ||
                anyModelBusy ||
                loadingSuite ||
                (suite?.routeCases.length ?? 0) === 0 ||
                (suite?.routeProblems.length ?? 0) > 0
              }
              onClick={() => void handleRunOllamaRoute()}
            >
              {runningRoute === "ollama"
                ? `Running Ollama Route (${selectedModel})…`
                : "Run Ollama Route"}
            </button>
          </div>
        </div>

        {suite && suite.routeProblems.length > 0 && (
          <div className="finding-list" style={{ marginBottom: 12 }}>
            {suite.routeProblems.map((prob, idx) => (
              <div key={`route-prob-${idx}`} className="finding-row">
                <span className="badge badge-err">ROUTE PROBLEM</span>
                <span className="finding-msg">{prob}</span>
              </div>
            ))}
          </div>
        )}

        {!routeReport ? (
          <div className="empty-state">
            {suite && suite.routeCases.length === 0
              ? "No routing cases defined in evals/routing.jsonl."
              : "Run Lexical Route (offline) or Run Ollama Route to measure routing accuracy and description confusions."}
          </div>
        ) : (
          <div className="route-results-stack">
            <div className="toolbar">
              <div className="toolbar-group">
                <span className="badge badge-info">
                  Router: {routeReport.router}
                </span>
                <span
                  className={
                    accuracyPct !== null && accuracyPct >= 80
                      ? "badge badge-ok"
                      : "badge badge-warn"
                  }
                >
                  Accuracy: {accuracyPct}% ({routeReport.right} /{" "}
                  {routeReport.total})
                </span>
                <span className="badge badge-neutral">
                  Failed: {failedRouteCases.length}
                </span>
              </div>
            </div>

            <div className="two-col-grid">
              <div>
                <h3 className="subsection-title">Failed Prompts</h3>
                {failedRouteCases.length === 0 ? (
                  <div className="empty-state">
                    All {routeReport.total} routing prompt(s) matched expected
                    assets.
                  </div>
                ) : (
                  <table className="action-table">
                    <thead>
                      <tr>
                        <th>Prompt</th>
                        <th>Expected</th>
                        <th>Chosen</th>
                      </tr>
                    </thead>
                    <tbody>
                      {failedRouteCases.map((item, idx) => (
                        <tr key={`fail-${idx}`}>
                          <td>{item.prompt}</td>
                          <td className="mono">{item.expected}</td>
                          <td className="mono">{item.chosen ?? "(none)"}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
              </div>

              <div>
                <h3 className="subsection-title">Confusion Pairs</h3>
                {sortedConfusions.length === 0 ? (
                  <div className="empty-state">
                    No confusion pairs recorded.
                  </div>
                ) : (
                  <table className="action-table">
                    <thead>
                      <tr>
                        <th>Expected &rarr; Chosen</th>
                        <th>Count</th>
                      </tr>
                    </thead>
                    <tbody>
                      {sortedConfusions.map((cp) => (
                        <tr key={cp.pair}>
                          <td className="mono">{cp.pair}</td>
                          <td className="mono">{cp.count}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
              </div>
            </div>
          </div>
        )}
      </section>

      <section className="card" aria-label="Eval tasks">
        <div className="section-header">
          <div>
            <h2 className="section-title">Eval Tasks</h2>
            <p className="section-subtitle">
              Runs baseline vs. with-asset generations via Ollama and grades each
              criterion with the selected judge model.
            </p>
          </div>
          <span className="badge badge-neutral">
            {suite?.tasks.length ?? 0} task(s)
          </span>
        </div>

        {suite && suite.taskProblems.length > 0 && (
          <div className="finding-list" style={{ marginBottom: 12 }}>
            {suite.taskProblems.map((prob, idx) => (
              <div key={`task-prob-${idx}`} className="finding-row">
                <span className="badge badge-err">TASK PROBLEM</span>
                <span className="finding-msg">{prob}</span>
              </div>
            ))}
          </div>
        )}

        {!suite || suite.tasks.length === 0 ? (
          <div className="empty-state">
            {loadingSuite
              ? "Loading eval tasks…"
              : "No eval tasks found under evals/tasks/*.md."}
          </div>
        ) : (
          <div className="eval-task-list">
            {suite.tasks.map((task) => {
              const isRunning = runningEvalTask === task.name;
              return (
                <article key={task.name} className="eval-task-card">
                  <div className="eval-task-main">
                    <div className="asset-head">
                      <span className="asset-name">{task.name}</span>
                      <span className="badge badge-info mono">{task.asset}</span>
                      <span className="badge badge-neutral">
                        {task.repeats} repeat{task.repeats === 1 ? "" : "s"}
                      </span>
                    </div>
                    <p className="eval-prompt-preview">{task.prompt}</p>
                  </div>
                  <div className="toolbar-group">
                    <button
                      type="button"
                      className="btn btn-sm"
                      disabled={openingFile === task.file}
                      onClick={() => void handleOpenFile(task.file)}
                    >
                      Open Task
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm btn-primary"
                      disabled={!ollamaReady || anyModelBusy}
                      onClick={() => void handleRunEval(task.name)}
                    >
                      {isRunning ? "Running Eval…" : "Run Eval + Judge"}
                    </button>
                  </div>
                </article>
              );
            })}
          </div>
        )}
      </section>

      {lastEvalRun && (
        <section className="card" aria-label="Latest eval run comparison">
          <div className="section-header">
            <div>
              <div className="toolbar-group">
                <h2 className="section-title">
                  Eval Output: {lastEvalRun.task}
                </h2>
                <span
                  className={
                    VERDICT_BADGE[lastEvalOverride ?? lastEvalRun.judge.verdict]
                  }
                >
                  {lastEvalOverride ?? lastEvalRun.judge.verdict}
                </span>
                {lastEvalOverride && (
                  <span className="badge badge-info">human override</span>
                )}
              </div>
              <p className="section-subtitle">
                Asset: <span className="mono">{lastEvalRun.asset}</span> ·
                Model: <span className="mono">{lastEvalRun.model}</span> ·
                Judge: <span className="mono">{lastEvalRun.judge_model}</span> ·
                File: <span className="mono">{lastEvalRun.result_file}</span>
              </p>
            </div>
            <div className="toolbar-group">
              <button
                type="button"
                className="btn btn-sm"
                disabled={openingFile === lastEvalRun.result_file}
                onClick={() => void handleOpenFile(lastEvalRun.result_file)}
              >
                Open in Editor
              </button>
              {OVERRIDE_VERDICTS.map((v) => (
                <button
                  key={v}
                  type="button"
                  className={`btn btn-sm ${
                    (lastEvalOverride ?? lastEvalRun.judge.verdict) === v
                      ? "btn-primary"
                      : ""
                  }`}
                  disabled={overridingKey !== null}
                  onClick={() =>
                    void handleOverrideVerdict(lastEvalRun.result_file, v, true)
                  }
                >
                  Override: {v}
                </button>
              ))}
            </div>
          </div>

          <div className="eval-compare-grid">
            <div className="eval-output-panel">
              <div className="eval-output-head">
                <strong>Baseline</strong>
                <span className="badge badge-neutral">Without asset</span>
              </div>
              <pre className="eval-output-pre">
                {lastEvalRun.baseline_output || "(empty output)"}
              </pre>
            </div>
            <div className="eval-output-panel">
              <div className="eval-output-head">
                <strong>With Asset</strong>
                <span className="badge badge-info">{lastEvalRun.asset}</span>
              </div>
              <pre className="eval-output-pre">
                {lastEvalRun.with_asset_output || "(empty output)"}
              </pre>
            </div>
          </div>

          {lastEvalRun.judge.summary && (
            <div className="eval-judge-summary">
              <strong>Judge Summary:</strong> {lastEvalRun.judge.summary}
            </div>
          )}

          {lastEvalRun.judge.criteria.length > 0 && (
            <table className="action-table" style={{ marginTop: 12 }}>
              <thead>
                <tr>
                  <th>Criterion</th>
                  <th>Baseline</th>
                  <th>With Asset</th>
                  <th>Note</th>
                </tr>
              </thead>
              <tbody>
                {lastEvalRun.judge.criteria.map((row, idx) => (
                  <tr key={`crit-${idx}`}>
                    <td>{row.criterion}</td>
                    <td className="mono">{row.baseline}</td>
                    <td className="mono">{row.with_asset}</td>
                    <td>{row.note}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </section>
      )}

      <section className="card" aria-label="Recorded eval results">
        <div className="section-header">
          <div>
            <h2 className="section-title">Recorded Eval Results</h2>
            <p className="section-subtitle">
              Historical runs under <span className="mono">evals/results/</span>
              . Override any verdict in 1 click or open the markdown record.
            </p>
          </div>
          <span className="badge badge-neutral">
            {suite?.results.length ?? 0} result(s)
          </span>
        </div>

        {!suite || suite.results.length === 0 ? (
          <div className="empty-state">
            No recorded eval results yet under evals/results/*.md.
          </div>
        ) : (
          <div className="table-scroll">
            <table className="action-table">
              <thead>
                <tr>
                  <th>Task</th>
                  <th>Asset</th>
                  <th>Model</th>
                  <th>Judge</th>
                  <th>Verdict</th>
                  <th>Override</th>
                  <th>Actions</th>
                </tr>
              </thead>
              <tbody>
                {suite.results.map((res) => (
                  <tr key={res.file}>
                    <td>
                      <div className="mono">{res.task}</div>
                      <div className="asset-path">{res.recorded}</div>
                    </td>
                    <td className="mono">{res.asset || "—"}</td>
                    <td className="mono">{res.model || "—"}</td>
                    <td className="mono">{res.judge ?? "—"}</td>
                    <td>
                      {res.verdict ? (
                        <span className={VERDICT_BADGE[res.verdict]}>
                          {res.verdict}
                        </span>
                      ) : (
                        <span className="badge badge-neutral">ungraded</span>
                      )}
                    </td>
                    <td>
                      {res.human_override ? (
                        <span className="badge badge-info">human</span>
                      ) : (
                        <span className="badge badge-neutral">auto</span>
                      )}
                    </td>
                    <td>
                      <div className="toolbar-group">
                        <button
                          type="button"
                          className="btn btn-sm"
                          disabled={openingFile === res.file}
                          onClick={() => void handleOpenFile(res.file)}
                        >
                          Open in Editor
                        </button>
                        {OVERRIDE_VERDICTS.map((v) => (
                          <button
                            key={v}
                            type="button"
                            className={`btn btn-sm ${
                              res.verdict === v ? "btn-primary" : ""
                            }`}
                            disabled={overridingKey !== null}
                            onClick={() =>
                              void handleOverrideVerdict(res.file, v, false)
                            }
                          >
                            {v}
                          </button>
                        ))}
                      </div>
                    </td>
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
