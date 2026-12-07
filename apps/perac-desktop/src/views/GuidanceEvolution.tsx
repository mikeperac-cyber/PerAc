import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  applyEvolution,
  createAsset,
  HARNESS_ORDER,
  listEvolutionHistory,
  listProviderModels,
  minePromptGaps,
  openInEditor,
  proposeEvolution,
  recommendForTask,
  rollbackEvolution,
  type EvolutionApplyReport,
  type EvolutionPlan,
  type EvolutionRecord,
  type GapReport,
  type ProposalKind,
  type ProviderKind,
  type RollbackReport,
  type ScaffoldResult,
  type SkillGap,
  type TaskGuidance,
} from "../api";
import {
  formatProposalDelta,
  formatProviderError,
  type OllamaErrorInfo,
} from "./viewHelpers";

interface GuidanceEvolutionProps {
  defaultProvider: ProviderKind;
  ollamaUrl: string;
  apiUrl: string | null;
  onRefresh: () => Promise<void>;
  onError: (err: unknown) => void;
}

const PROPOSAL_KIND_BADGE: Record<ProposalKind, string> = {
  "rewrite-description": "badge badge-info",
  "create-eval-task": "badge badge-ok",
  "add-route-cases": "badge badge-warn",
};

const GAP_DAYS_OPTIONS: readonly { value: number; label: string }[] = [
  { value: 30, label: "Last 30 days" },
  { value: 90, label: "Last 90 days" },
  { value: 0, label: "All time" },
];

export function GuidanceEvolutionView({
  defaultProvider,
  ollamaUrl,
  apiUrl,
  onRefresh,
  onError,
}: GuidanceEvolutionProps) {
  // 1. Smart Task Advisor
  const [taskInput, setTaskInput] = useState("");
  const [advising, setAdvising] = useState(false);
  const [guidance, setGuidance] = useState<TaskGuidance | null>(null);
  const [openingPath, setOpeningPath] = useState<string | null>(null);

  // 2. Self-Evolution Studio
  const [evoMode, setEvoMode] = useState<"offline" | "llm">("offline");
  const [selectedProvider, setSelectedProvider] =
    useState<ProviderKind>(defaultProvider);
  const [providerUrlDraft, setProviderUrlDraft] = useState<string>(
    defaultProvider === "openai-compat"
      ? (apiUrl ?? "http://127.0.0.1:1234/v1")
      : ollamaUrl,
  );
  const providerUrlDraftRef = useRef(providerUrlDraft);
  providerUrlDraftRef.current = providerUrlDraft;
  const modelsReqIdRef = useRef(0);
  const [models, setModels] = useState<string[]>([]);
  const [selectedModel, setSelectedModel] = useState("");
  const [loadingModels, setLoadingModels] = useState(false);
  const [providerError, setProviderError] = useState<OllamaErrorInfo | null>(
    null,
  );

  const [proposing, setProposing] = useState(false);
  const [plan, setPlan] = useState<EvolutionPlan | null>(null);
  const [selectedIds, setSelectedIds] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [applyingEvo, setApplyingEvo] = useState<"dry" | "apply" | null>(null);
  const [applyReport, setApplyReport] = useState<EvolutionApplyReport | null>(
    null,
  );

  // 3. Evolution History & Rollback
  const [history, setHistory] = useState<EvolutionRecord[]>([]);
  const [loadingHistory, setLoadingHistory] = useState(true);
  const [rollingBackId, setRollingBackId] = useState<string | null>(null);
  const [rollbackReport, setRollbackReport] = useState<RollbackReport | null>(
    null,
  );

  // 4. Transcript Prompt Gap Miner
  const [gapDays, setGapDays] = useState<number>(90);
  const [minCountDraft, setMinCountDraft] = useState<string>("3");
  const [mining, setMining] = useState(false);
  const [gapReport, setGapReport] = useState<GapReport | null>(null);
  const [scaffoldingGap, setScaffoldingGap] = useState<string | null>(null);
  const [scaffoldedResults, setScaffoldedResults] = useState<
    Record<string, ScaffoldResult>
  >({});

  useEffect(() => {
    const nextUrl =
      defaultProvider === "openai-compat"
        ? (apiUrl ?? "http://127.0.0.1:1234/v1")
        : ollamaUrl;
    setSelectedProvider(defaultProvider);
    setProviderUrlDraft(nextUrl);
    providerUrlDraftRef.current = nextUrl;
  }, [defaultProvider, ollamaUrl, apiUrl]);

  const loadHistory = useCallback(async () => {
    setLoadingHistory(true);
    try {
      const records = await listEvolutionHistory();
      setHistory(records);
    } catch (err) {
      onError(err);
    } finally {
      setLoadingHistory(false);
    }
  }, [onError]);

  const loadModels = useCallback(
    async (provider: ProviderKind, customUrl?: string) => {
      const reqId = ++modelsReqIdRef.current;
      setLoadingModels(true);
      setProviderError(null);
      try {
        const trimmedUrl = (customUrl ?? providerUrlDraftRef.current).trim();
        const list = await listProviderModels({
          provider,
          apiUrl: trimmedUrl ? trimmedUrl : undefined,
        });
        if (reqId !== modelsReqIdRef.current) {
          return;
        }
        setModels(list);
        setSelectedModel((prev) =>
          prev && list.includes(prev) ? prev : (list[0] ?? ""),
        );
      } catch (err) {
        if (reqId !== modelsReqIdRef.current) {
          return;
        }
        setModels([]);
        setProviderError(formatProviderError(err, provider));
      } finally {
        if (reqId === modelsReqIdRef.current) {
          setLoadingModels(false);
        }
      }
    },
    [],
  );

  useEffect(() => {
    void loadHistory();
  }, [loadHistory]);

  useEffect(() => {
    if (evoMode === "llm") {
      void loadModels(selectedProvider, providerUrlDraftRef.current);
    }
  }, [evoMode, selectedProvider, ollamaUrl, apiUrl, loadModels]);

  async function handleOpenPath(relPath: string) {
    setOpeningPath(relPath);
    try {
      await openInEditor(relPath);
    } catch (err) {
      onError(err);
    } finally {
      setOpeningPath(null);
    }
  }

  async function handleAdvise(e: React.FormEvent) {
    e.preventDefault();
    const trimmed = taskInput.trim();
    if (!trimmed || advising) {
      return;
    }
    setAdvising(true);
    try {
      const res = await recommendForTask(trimmed, 6);
      setGuidance(res);
    } catch (err) {
      onError(err);
    } finally {
      setAdvising(false);
    }
  }

  async function handlePropose() {
    if (proposing) {
      return;
    }
    if (evoMode === "llm" && !selectedModel.trim()) {
      setProviderError({
        headline: "Select a model for LLM-assisted evolution",
        hint: "Choose a loaded model or switch to Offline mode for deterministic proposals.",
        raw: "No model selected.",
      });
      return;
    }
    setProposing(true);
    setApplyReport(null);
    setProviderError(null);
    try {
      const nextPlan = await proposeEvolution(
        evoMode === "llm"
          ? {
              model: selectedModel,
              provider: selectedProvider,
              apiUrl: providerUrlDraft.trim() || undefined,
              timeoutSecs: 120,
            }
          : undefined,
      );
      setPlan(nextPlan);
      setSelectedIds(
        new Set(
          nextPlan.proposals
            .filter((p) => p.verified_improvement)
            .map((p) => p.id),
        ),
      );
    } catch (err) {
      if (evoMode === "llm") {
        setProviderError(formatProviderError(err, selectedProvider));
      } else {
        onError(err);
      }
    } finally {
      setProposing(false);
    }
  }

  function toggleProposalSelection(id: string, checked: boolean) {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (checked) {
        next.add(id);
      } else {
        next.delete(id);
      }
      return next;
    });
  }

  const selectedProposals = useMemo(
    () => (plan ? plan.proposals.filter((p) => selectedIds.has(p.id)) : []),
    [plan, selectedIds],
  );

  async function handleApplySelected(apply: boolean) {
    if (selectedProposals.length === 0 || applyingEvo !== null) {
      return;
    }
    setApplyingEvo(apply ? "apply" : "dry");
    try {
      const report = await applyEvolution(selectedProposals, apply);
      setApplyReport(report);
      if (apply) {
        setPlan(null);
        setSelectedIds(new Set());
        await Promise.all([loadHistory(), onRefresh()]);
      }
    } catch (err) {
      onError(err);
    } finally {
      setApplyingEvo(null);
    }
  }

  async function handleRollback(id: string, apply: boolean) {
    if (rollingBackId !== null) {
      return;
    }
    setRollingBackId(id);
    try {
      const report = await rollbackEvolution(id, apply);
      setRollbackReport(report);
      if (apply) {
        setPlan(null);
        setSelectedIds(new Set());
        await Promise.all([loadHistory(), onRefresh()]);
      }
    } catch (err) {
      onError(err);
    } finally {
      setRollingBackId(null);
    }
  }

  const parsedMinCount = useMemo(() => {
    const trimmed = minCountDraft.trim();
    if (!/^\d+$/.test(trimmed)) {
      return null;
    }
    const val = Number.parseInt(trimmed, 10);
    return Number.isSafeInteger(val) && val >= 1 && val <= 1000 ? val : null;
  }, [minCountDraft]);

  async function handleMineGaps() {
    if (mining || parsedMinCount === null) {
      return;
    }
    setMining(true);
    try {
      const report = await minePromptGaps({
        days: gapDays,
        minCount: parsedMinCount,
        maxGaps: 10,
      });
      setGapReport(report);
    } catch (err) {
      onError(err);
    } finally {
      setMining(false);
    }
  }

  async function handleScaffoldGap(gap: SkillGap) {
    if (scaffoldingGap !== null) {
      return;
    }
    setScaffoldingGap(gap.suggested_name);
    try {
      const res = await createAsset({
        assetType: "skill",
        name: gap.suggested_name,
        description: gap.suggested_description,
        harnesses: [...HARNESS_ORDER],
        withEval: true,
      });
      setScaffoldedResults((prev) => ({
        ...prev,
        [gap.suggested_name]: res,
      }));
      await onRefresh();
    } catch (err) {
      onError(err);
    } finally {
      setScaffoldingGap(null);
    }
  }

  return (
    <>
      {/* Section 1: Smart Task Advisor */}
      <section className="card" aria-label="Smart Task Advisor">
        <div className="section-header">
          <div>
            <h2 className="section-title">Smart Task Advisor</h2>
            <p className="section-subtitle">
              Describe what you are building or debugging to match active skills,
              agents, plugins, and an ordered execution workflow.
            </p>
          </div>
        </div>

        <form className="toolbar" onSubmit={(e) => void handleAdvise(e)}>
          <input
            type="text"
            className="input input-grow"
            aria-label="Describe your task"
            placeholder="e.g., review auth endpoint security, write tests, and plan schema migration…"
            value={taskInput}
            onChange={(e) => setTaskInput(e.target.value)}
          />
          <button
            type="submit"
            className="btn btn-primary"
            disabled={advising || !taskInput.trim()}
          >
            {advising ? "Advising…" : "Advise"}
          </button>
        </form>

        {guidance && (
          <div className="advisor-results">
            {guidance.ambiguity_warning && (
              <div className="banner banner-warn" role="alert">
                <span className="banner-message">
                  {guidance.ambiguity_warning}
                </span>
              </div>
            )}

            {guidance.recommended_plugins.length > 0 && (
              <div className="toolbar-group">
                <span className="control-label">Matching Plugins:</span>
                {guidance.recommended_plugins.map((pluginName) => (
                  <span key={pluginName} className="badge badge-info">
                    plugin: {pluginName}
                  </span>
                ))}
              </div>
            )}

            {guidance.workflow.length > 0 && (
              <div className="workflow-section">
                <h3 className="subsection-title">Synthesized Workflow Chain</h3>
                <div className="workflow-chain">
                  {guidance.workflow.map((step) => (
                    <div key={`${step.step}-${step.asset_path}`} className="workflow-step-card">
                      <div className="workflow-step-head">
                        <span className="workflow-step-num">{step.step}</span>
                        <span className="badge badge-info">{step.phase}</span>
                      </div>
                      <div className="mono workflow-step-asset">
                        {step.asset_path}
                      </div>
                      <div className="workflow-step-reason">{step.reason}</div>
                      <button
                        type="button"
                        className="btn btn-sm"
                        disabled={openingPath === step.asset_path}
                        onClick={() => void handleOpenPath(step.asset_path)}
                      >
                        Open
                      </button>
                    </div>
                  ))}
                </div>
              </div>
            )}

            <div>
              <h3 className="subsection-title">
                Ranked Recommendations ({guidance.recommendations.length})
              </h3>
              {guidance.recommendations.length === 0 ? (
                <div className="empty-state">
                  No active skills or agents matched this prompt. Try different
                  keywords or mine transcript gaps below.
                </div>
              ) : (
                <div className="advisor-rec-list">
                  {guidance.recommendations.map((rec) => {
                    const pct = Math.round(rec.confidence * 100);
                    return (
                      <article key={rec.path} className="advisor-rec-card">
                        <div className="advisor-rec-main">
                          <div className="asset-head">
                            <span className="asset-name">{rec.name}</span>
                            <span className="badge badge-info">
                              {rec.asset_type}
                            </span>
                            <span className="asset-path">{rec.path}</span>
                          </div>
                          <p className="asset-desc">{rec.description}</p>
                          {rec.matched_terms.length > 0 && (
                            <div className="chip-row">
                              {rec.matched_terms.map((term) => (
                                <span
                                  key={term}
                                  className="metric-chip mono"
                                >
                                  {term}
                                </span>
                              ))}
                            </div>
                          )}
                        </div>

                        <div className="advisor-rec-aside">
                          <div className="confidence-row">
                            <span className="control-label">Confidence</span>
                            <span className="mono">{pct}%</span>
                          </div>
                          <div
                            className="budget-track"
                            role="progressbar"
                            aria-valuenow={pct}
                            aria-valuemin={0}
                            aria-valuemax={100}
                            aria-label={`${rec.name} confidence`}
                          >
                            <div
                              className={`budget-fill ${pct >= 70 ? "ok" : pct >= 40 ? "" : "warn"}`}
                              style={{ width: `${pct}%` }}
                            />
                          </div>
                          <button
                            type="button"
                            className="btn btn-sm"
                            disabled={openingPath === rec.path}
                            onClick={() => void handleOpenPath(rec.path)}
                          >
                            {openingPath === rec.path
                              ? "Opening…"
                              : "Open in Editor"}
                          </button>
                        </div>
                      </article>
                    );
                  })}
                </div>
              )}
            </div>
          </div>
        )}
      </section>

      {/* Section 2: Self-Evolution Studio */}
      <section className="card" aria-label="Self-Evolution Studio">
        <div className="section-header">
          <div>
            <h2 className="section-title">Self-Evolution Studio</h2>
            <p className="section-subtitle">
              Detect description collisions, missed route prompts, and missing
              eval tasks; verify improvements before touching disk.
            </p>
          </div>
          <div className="toolbar-group">
            <div className="filter-pills" role="group" aria-label="Evolution mode">
              <button
                type="button"
                className={`btn btn-sm ${evoMode === "offline" ? "btn-primary" : ""}`}
                onClick={() => {
                  modelsReqIdRef.current += 1;
                  setLoadingModels(false);
                  setProviderError(null);
                  setEvoMode("offline");
                }}
              >
                Offline
              </button>
              <button
                type="button"
                className={`btn btn-sm ${evoMode === "llm" ? "btn-primary" : ""}`}
                onClick={() => setEvoMode("llm")}
              >
                LLM-Assisted
              </button>
            </div>
            <button
              type="button"
              className="btn btn-primary"
              disabled={proposing || (evoMode === "llm" && !selectedModel)}
              onClick={() => void handlePropose()}
            >
              {proposing ? "Analyzing…" : "Analyze & Propose"}
            </button>
          </div>
        </div>

        {evoMode === "llm" && (
          <div className="provider-toolbar">
            <div className="toolbar-group">
              <label className="control-label" htmlFor="evo-provider-select">
                Provider
              </label>
              <select
                id="evo-provider-select"
                className="select"
                value={selectedProvider}
                disabled={proposing}
                onChange={(e) => {
                  const nextProv = e.target.value as ProviderKind;
                  const nextUrl =
                    nextProv === "openai-compat"
                      ? (apiUrl ?? "http://127.0.0.1:1234/v1")
                      : ollamaUrl;
                  setSelectedProvider(nextProv);
                  setProviderUrlDraft(nextUrl);
                  providerUrlDraftRef.current = nextUrl;
                }}
              >
                <option value="ollama">Ollama</option>
                <option value="openai-compat">OpenAI-compatible</option>
              </select>

              <label className="control-label" htmlFor="evo-api-url">
                Endpoint
              </label>
              <input
                id="evo-api-url"
                type="text"
                className="input mono"
                value={providerUrlDraft}
                disabled={proposing}
                onChange={(e) => {
                  providerUrlDraftRef.current = e.target.value;
                  setProviderUrlDraft(e.target.value);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void loadModels(
                      selectedProvider,
                      providerUrlDraftRef.current,
                    );
                  }
                }}
                placeholder={
                  selectedProvider === "openai-compat"
                    ? "http://127.0.0.1:1234/v1"
                    : "http://127.0.0.1:11434"
                }
              />

              <label className="control-label" htmlFor="evo-model-select">
                Model
              </label>
              <select
                id="evo-model-select"
                className="select"
                value={selectedModel}
                disabled={loadingModels || models.length === 0 || proposing}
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

              <button
                type="button"
                className="btn btn-sm"
                disabled={loadingModels || proposing}
                onClick={() =>
                  void loadModels(selectedProvider, providerUrlDraftRef.current)
                }
              >
                {loadingModels ? "Loading…" : "Refresh Models"}
              </button>
            </div>
          </div>
        )}

        {evoMode === "llm" && providerError && (
          <div className="banner banner-warn ollama-banner" style={{ marginTop: 10 }}>
            <div className="ollama-banner-body">
              <strong>{providerError.headline}</strong>
              <span>{providerError.hint}</span>
              <span className="mono ollama-raw">{providerError.raw}</span>
            </div>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() =>
                void loadModels(selectedProvider, providerUrlDraftRef.current)
              }
            >
              Retry
            </button>
          </div>
        )}

        {applyReport && (
          <div
            className={`banner ${applyReport.apply ? "banner-success" : "banner-warn"}`}
            style={{ marginTop: 12 }}
          >
            <div className="ollama-banner-body">
              <strong>
                {applyReport.apply
                  ? `Applied ${applyReport.applied_proposals.length} proposal(s)${applyReport.record_id ? ` — Snapshot ID: ${applyReport.record_id}` : ""}`
                  : `Dry-Run Preview: ${applyReport.applied_proposals.length} proposal(s) would touch ${applyReport.touched_files.length} file(s)`}
              </strong>
              {applyReport.touched_files.length > 0 && (
                <span className="mono">
                  Files: {applyReport.touched_files.join(", ")}
                </span>
              )}
            </div>
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              onClick={() => setApplyReport(null)}
            >
              Dismiss
            </button>
          </div>
        )}

        {!plan ? (
          <div className="empty-state" style={{ marginTop: 12 }}>
            Click <strong>Analyze &amp; Propose</strong> to inspect candidate
            description rewrites, missing eval tasks, and routing regression
            cases.
          </div>
        ) : (
          <div className="evolution-plan-wrap">
            <div className="toolbar" style={{ marginTop: 12 }}>
              <div className="toolbar-group">
                <span className="badge badge-info">
                  Provider: {plan.provider}
                </span>
                <span className="badge badge-neutral">
                  Baseline accuracy:{" "}
                  {plan.baseline_accuracy !== null
                    ? `${Math.round(plan.baseline_accuracy * 100)}%`
                    : "N/A"}
                </span>
                <span className="badge badge-neutral">
                  Baseline collisions: {plan.baseline_collisions}
                </span>
                <span className="badge badge-neutral">
                  {plan.proposals.length} proposal(s)
                </span>
              </div>

              {plan.proposals.length > 0 && (
                <div className="toolbar-group">
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() =>
                      setSelectedIds(new Set(plan.proposals.map((p) => p.id)))
                    }
                  >
                    Select All
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => setSelectedIds(new Set())}
                  >
                    Clear
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={
                      selectedProposals.length === 0 || applyingEvo !== null
                    }
                    onClick={() => void handleApplySelected(false)}
                  >
                    {applyingEvo === "dry"
                      ? "Previewing…"
                      : `Preview Apply (Dry-Run) (${selectedProposals.length})`}
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm btn-primary"
                    disabled={
                      selectedProposals.length === 0 || applyingEvo !== null
                    }
                    onClick={() => void handleApplySelected(true)}
                  >
                    {applyingEvo === "apply"
                      ? "Applying…"
                      : `Apply Selected (${selectedProposals.length})`}
                  </button>
                </div>
              )}
            </div>

            {plan.proposals.length === 0 ? (
              <div className="empty-state" style={{ marginTop: 12 }}>
                No evolution proposals needed — routing, collisions, and eval
                coverage look clean.
              </div>
            ) : (
              <div className="proposal-list">
                {plan.proposals.map((proposal) => {
                  const checked = selectedIds.has(proposal.id);
                  const delta = formatProposalDelta(proposal.metrics);
                  return (
                    <article key={proposal.id} className="proposal-card">
                      <div className="proposal-head">
                        <label className="checkbox-pill">
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={(e) =>
                              toggleProposalSelection(
                                proposal.id,
                                e.target.checked,
                              )
                            }
                          />
                          <span className="proposal-title">
                            {proposal.title}
                          </span>
                        </label>
                        <div className="toolbar-group">
                          <span className={PROPOSAL_KIND_BADGE[proposal.kind]}>
                            {proposal.kind}
                          </span>
                          <span
                            className={
                              proposal.verified_improvement
                                ? "badge badge-ok"
                                : "badge badge-warn"
                            }
                          >
                            {proposal.verified_improvement
                              ? "verified improvement"
                              : "unverified"}
                          </span>
                        </div>
                      </div>

                      <div className="proposal-meta mono">
                        Target: {proposal.target_file} · Asset:{" "}
                        {proposal.asset_path}
                      </div>
                      <p className="proposal-rationale">{proposal.rationale}</p>

                      <div className="toolbar-group">
                        <span className="badge badge-neutral">
                          {delta.accuracyText}
                        </span>
                        <span className="badge badge-neutral">
                          {delta.collisionsText}
                        </span>
                      </div>

                      <div className="diff-container">
                        {proposal.before_text !== null && (
                          <pre className="diff-block diff-del">
                            {`- ${proposal.before_text}`}
                          </pre>
                        )}
                        <pre className="diff-block diff-add">
                          {proposal.after_text
                            .split("\n")
                            .map((line) => `+ ${line}`)
                            .join("\n")}
                        </pre>
                      </div>
                    </article>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </section>

      {/* Section 3: Evolution History & 1-Click Rollback */}
      <section className="card" aria-label="Evolution History and Rollback">
        <div className="section-header">
          <div>
            <h2 className="section-title">
              Evolution History &amp; 1-Click Rollback
            </h2>
            <p className="section-subtitle">
              Atomic pre-mutation snapshots stored in{" "}
              <span className="mono">.perac-evolution/</span>.
            </p>
          </div>
          <div className="toolbar-group">
            <span className="badge badge-neutral">
              {history.length} snapshot(s)
            </span>
            <button
              type="button"
              className="btn btn-sm"
              disabled={loadingHistory}
              onClick={() => void loadHistory()}
            >
              {loadingHistory ? "Refreshing…" : "Refresh History"}
            </button>
          </div>
        </div>

        {rollbackReport && (
          <div
            className={`banner ${rollbackReport.apply ? "banner-success" : "banner-warn"}`}
            style={{ marginBottom: 12 }}
          >
            <div className="ollama-banner-body">
              <strong>
                {rollbackReport.apply
                  ? `Rolled back evolution ${rollbackReport.record_id}`
                  : `Dry-Run Rollback Preview for ${rollbackReport.record_id}`}
              </strong>
              <span>
                Restored: {rollbackReport.restored_files.join(", ") || "none"} ·
                Deleted: {rollbackReport.deleted_files.join(", ") || "none"}
              </span>
            </div>
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              onClick={() => setRollbackReport(null)}
            >
              Dismiss
            </button>
          </div>
        )}

        {loadingHistory ? (
          <div className="empty-state">Loading evolution snapshots…</div>
        ) : history.length === 0 ? (
          <div className="empty-state">
            No evolution snapshots recorded yet.
          </div>
        ) : (
          <div className="history-timeline">
            {history.map((record) => (
              <article key={record.id} className="history-item">
                <div className="history-item-head">
                  <div className="toolbar-group">
                    <span className="mono history-id">{record.id}</span>
                    <span
                      className={
                        record.rolled_back
                          ? "badge badge-neutral"
                          : "badge badge-ok"
                      }
                    >
                      {record.rolled_back ? "rolled back" : "active"}
                    </span>
                    <span className="asset-path">{record.timestamp}</span>
                  </div>
                  {!record.rolled_back && (
                    <div className="toolbar-group">
                      <button
                        type="button"
                        className="btn btn-sm"
                        disabled={rollingBackId !== null}
                        onClick={() => void handleRollback(record.id, false)}
                      >
                        Preview Rollback
                      </button>
                      <button
                        type="button"
                        className="btn btn-sm btn-primary"
                        disabled={rollingBackId !== null}
                        onClick={() => void handleRollback(record.id, true)}
                      >
                        {rollingBackId === record.id
                          ? "Rolling Back…"
                          : "Rollback"}
                      </button>
                    </div>
                  )}
                </div>
                <div className="history-summary">{record.summary}</div>
                <div className="chip-row">
                  {record.files_touched.map((file) => (
                    <span key={file} className="metric-chip mono">
                      {file}
                    </span>
                  ))}
                </div>
              </article>
            ))}
          </div>
        )}
      </section>

      {/* Section 4: Transcript Prompt Gap Miner */}
      <section className="card" aria-label="Transcript Prompt Gap Miner">
        <div className="section-header">
          <div>
            <h2 className="section-title">Transcript Prompt Gap Miner</h2>
            <p className="section-subtitle">
              Discover recurring prompt clusters in Claude &amp; Codex JSONL logs
              that lack an active skill and scaffold them with evals in 1 click.
            </p>
          </div>
          <div className="toolbar-group">
            <label className="control-label" htmlFor="gap-days-select">
              Window
            </label>
            <select
              id="gap-days-select"
              className="select"
              value={gapDays}
              disabled={mining}
              onChange={(e) => setGapDays(Number(e.target.value))}
            >
              {GAP_DAYS_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>

            <label className="control-label" htmlFor="gap-min-count">
              Min occurrences
            </label>
            <input
              id="gap-min-count"
              type="number"
              min={1}
              max={1000}
              className="input stale-days-input mono"
              value={minCountDraft}
              disabled={mining}
              onChange={(e) => setMinCountDraft(e.target.value)}
            />

            <button
              type="button"
              className="btn btn-primary"
              disabled={mining || parsedMinCount === null}
              onClick={() => void handleMineGaps()}
            >
              {mining ? "Mining…" : "Mine Transcripts"}
            </button>
          </div>
        </div>

        {!gapReport ? (
          <div className="empty-state">
            Click <strong>Mine Transcripts</strong> to scan local logs for
            uncovered recurring workflows.
          </div>
        ) : (
          <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="toolbar-group">
              <span className="badge badge-neutral mono">
                {gapReport.scanned_files} file(s) scanned
              </span>
              <span className="badge badge-neutral mono">
                {gapReport.extracted_prompts} prompt(s) extracted
              </span>
              <span className="badge badge-info">
                {gapReport.gaps.length} gap cluster(s)
              </span>
            </div>

            {gapReport.gaps.length === 0 ? (
              <div className="empty-state">
                No uncovered prompt clusters met the minimum occurrence
                threshold.
              </div>
            ) : (
              <div className="gap-list">
                {gapReport.gaps.map((gap) => {
                  const scaffolded = scaffoldedResults[gap.suggested_name];
                  return (
                    <article key={gap.cluster} className="gap-card">
                      <div className="proposal-head">
                        <div className="toolbar-group">
                          <strong className="mono">{gap.suggested_name}</strong>
                          <span className="badge badge-warn">
                            {gap.occurrences} occurrences
                          </span>
                          <span className="badge badge-neutral">
                            cluster: {gap.cluster}
                          </span>
                          {gap.nearest_asset && (
                            <span className="badge badge-neutral mono">
                              nearest: {gap.nearest_asset} (
                              {Math.round(gap.nearest_score * 100)}%)
                            </span>
                          )}
                        </div>

                        {scaffolded ? (
                          <div className="toolbar-group">
                            <span className="badge badge-ok">
                              Scaffolded {scaffolded.path}
                            </span>
                            <button
                              type="button"
                              className="btn btn-sm"
                              onClick={() =>
                                void handleOpenPath(scaffolded.entry_file)
                              }
                            >
                              Open Skill
                            </button>
                          </div>
                        ) : (
                          <button
                            type="button"
                            className="btn btn-sm btn-primary"
                            disabled={scaffoldingGap !== null}
                            onClick={() => void handleScaffoldGap(gap)}
                          >
                            {scaffoldingGap === gap.suggested_name
                              ? "Scaffolding…"
                              : "1-Click Scaffold Skill"}
                          </button>
                        )}
                      </div>

                      <p className="asset-desc">{gap.suggested_description}</p>

                      {gap.sample_prompts.length > 0 && (
                        <div className="sample-prompts">
                          {gap.sample_prompts.map((sample, idx) => (
                            <div
                              key={`${gap.cluster}-${idx}`}
                              className="sample-prompt-row"
                            >
                              “{sample}”
                            </div>
                          ))}
                        </div>
                      )}
                    </article>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </section>
    </>
  );
}
