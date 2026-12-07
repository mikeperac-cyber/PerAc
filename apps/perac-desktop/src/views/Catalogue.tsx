import { useCallback, useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  HARNESS_ORDER,
  applyImport,
  createAsset,
  filterCatalogueAssets,
  openInEditor,
  previewAssetBudget,
  previewImport,
  runAudit,
  setAssetStatus,
  setProfileMembership,
  summarizeSyncActions,
  syncPlugin,
  type AssetBudgetPreviewDto,
  type AssetStatus,
  type AssetType,
  type AuditReport,
  type AuditSeverity,
  type CatalogueDto,
  type Collision,
  type HarnessKind,
  type ImportReport,
  type ScaffoldResult,
  type SyncReport,
} from "../api";
import {
  nextNewAssetDescription,
  sortAuditFindingsBySeverity,
  trustGradeTone,
  type ScaffoldableAssetType,
} from "./viewHelpers";

interface CatalogueProps {
  catalogue: CatalogueDto | null;
  loading: boolean;
  initialAudit?: AuditReport | null;
  openSecurityRequested?: boolean;
  onConsumeOpenSecurity?: () => void;
  openImportRequested?: boolean;
  onConsumeOpenImport?: () => void;
  externalPluginSync?: { plugin: string; report: SyncReport } | null;
  onClearExternalPluginSync?: () => void;
  onRefresh: () => Promise<void>;
  onError: (err: unknown) => void;
}

const STATUS_BADGE: Record<AssetStatus, string> = {
  active: "badge badge-ok",
  trial: "badge badge-warn",
  deprecated: "badge badge-neutral",
};

const AUDIT_SEVERITY_BADGE: Record<AuditSeverity, string> = {
  critical: "badge badge-err",
  high: "badge badge-warn",
  medium: "badge badge-info",
  low: "badge badge-neutral",
};

const KEBAB_NAME_RE = /^[a-z0-9][a-z0-9-]*$/;

export function CatalogueView({
  catalogue,
  loading,
  initialAudit,
  openSecurityRequested,
  onConsumeOpenSecurity,
  openImportRequested,
  onConsumeOpenImport,
  externalPluginSync,
  onClearExternalPluginSync,
  onRefresh,
  onError,
}: CatalogueProps) {
  const [query, setQuery] = useState("");
  const [assetType, setAssetType] = useState<AssetType | "all">("all");
  const [statusFilter, setStatusFilter] = useState<AssetStatus | "all">("all");
  const [pendingKeys, setPendingKeys] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [notice, setNotice] = useState<{
    message: string;
    openPath?: string;
  } | null>(null);

  // Security Audit panel state
  const [auditOpen, setAuditOpen] = useState(false);
  const [auditReport, setAuditReport] = useState<AuditReport | null>(
    initialAudit ?? null,
  );
  const [auditing, setAuditing] = useState(false);

  // Quarantined Import modal state
  const [importModalOpen, setImportModalOpen] = useState(false);
  const [importSource, setImportSource] = useState("");
  const [importName, setImportName] = useState("");
  const [importSubpath, setImportSubpath] = useState("");
  const [importRef, setImportRef] = useState("");
  const [importAllowRisky, setImportAllowRisky] = useState(false);
  const [importPreview, setImportPreview] = useState<ImportReport | null>(null);
  const [previewingImport, setPreviewingImport] = useState(false);
  const [applyingImport, setApplyingImport] = useState(false);

  // Plugin sync state
  const [pluginTarget, setPluginTarget] = useState<HarnessKind | "">("");
  const [localPluginSync, setLocalPluginSync] = useState<{
    plugin: string;
    report: SyncReport;
  } | null>(null);

  // + New Asset Modal state
  const [newModalOpen, setNewModalOpen] = useState(false);
  const [newAssetType, setNewAssetType] =
    useState<ScaffoldableAssetType>("skill");
  const [newName, setNewName] = useState("");
  const [newDescription, setNewDescription] = useState("Use when ");
  const [newHarnesses, setNewHarnesses] = useState<string[]>([
    ...HARNESS_ORDER,
  ]);
  const [newWithEval, setNewWithEval] = useState(true);
  const [creatingAsset, setCreatingAsset] = useState(false);
  const [budgetPreview, setBudgetPreview] =
    useState<AssetBudgetPreviewDto | null>(null);
  const [loadingPreview, setLoadingPreview] = useState(false);

  const handleRunSecurityAudit = useCallback(async () => {
    setAuditing(true);
    try {
      const report = await runAudit();
      setAuditReport(report);
    } catch (err) {
      onError(err);
    } finally {
      setAuditing(false);
    }
  }, [onError]);

  useEffect(() => {
    if (initialAudit && !auditReport) {
      setAuditReport(initialAudit);
    }
  }, [initialAudit, auditReport]);

  useEffect(() => {
    if (!openSecurityRequested) {
      return;
    }
    onConsumeOpenSecurity?.();
    setAuditOpen(true);
    void handleRunSecurityAudit();
  }, [openSecurityRequested, onConsumeOpenSecurity, handleRunSecurityAudit]);

  const resetAndOpenImportModal = useCallback(() => {
    setImportSource("");
    setImportName("");
    setImportSubpath("");
    setImportRef("");
    setImportAllowRisky(false);
    setImportPreview(null);
    setImportModalOpen(true);
  }, []);

  useEffect(() => {
    if (!openImportRequested) {
      return;
    }
    onConsumeOpenImport?.();
    resetAndOpenImportModal();
  }, [openImportRequested, onConsumeOpenImport, resetAndOpenImportModal]);

  const addPendingKey = (key: string) => {
    setPendingKeys((prev) => {
      const next = new Set(prev);
      next.add(key);
      return next;
    });
  };

  const removePendingKey = (key: string) => {
    setPendingKeys((prev) => {
      const next = new Set(prev);
      next.delete(key);
      return next;
    });
  };

  useEffect(() => {
    if (!importModalOpen) {
      return;
    }
    const handleKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !previewingImport && !applyingImport) {
        setImportModalOpen(false);
      }
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [importModalOpen, previewingImport, applyingImport]);

  useEffect(() => {
    if (!newModalOpen) {
      return;
    }
    const handleKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !creatingAsset) {
        setNewModalOpen(false);
      }
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [newModalOpen, creatingAsset]);

  useEffect(() => {
    if (!importModalOpen) {
      return;
    }
    const handleKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !previewingImport && !applyingImport) {
        setImportModalOpen(false);
      }
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [importModalOpen, previewingImport, applyingImport]);

  useEffect(() => {
    if (!newModalOpen) {
      setBudgetPreview(null);
      setLoadingPreview(false);
      return;
    }

    const trimmedName = newName.trim();
    const trimmedDesc = newDescription.trim();
    if (!trimmedName && !trimmedDesc) {
      setBudgetPreview({ tokens: 0, collisions: [] });
      setLoadingPreview(false);
      return;
    }

    let cancelled = false;
    setLoadingPreview(true);
    const timer = window.setTimeout(() => {
      previewAssetBudget(trimmedName, trimmedDesc)
        .then((res) => {
          if (!cancelled) {
            setBudgetPreview(res);
          }
        })
        .catch(() => {
          if (!cancelled) {
            setBudgetPreview(null);
          }
        })
        .finally(() => {
          if (!cancelled) {
            setLoadingPreview(false);
          }
        });
    }, 200);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [newModalOpen, newName, newDescription]);

  const filteredAssets = useMemo(() => {
    if (!catalogue) {
      return [];
    }
    return filterCatalogueAssets(catalogue.assets, {
      query,
      assetType,
      status: statusFilter,
    });
  }, [catalogue, query, assetType, statusFilter]);

  const collisionsByPath = useMemo(() => {
    const map = new Map<string, { peer: string; similarity: number }[]>();
    for (const col of catalogue?.collisions ?? ([] as Collision[])) {
      const listA = map.get(col.a) ?? [];
      listA.push({ peer: col.b, similarity: col.similarity });
      map.set(col.a, listA);

      const listB = map.get(col.b) ?? [];
      listB.push({ peer: col.a, similarity: col.similarity });
      map.set(col.b, listB);
    }
    return map;
  }, [catalogue]);

  const profileMembershipByName = useMemo(() => {
    const map = new Map<
      string,
      {
        skills: Set<string>;
        agents: Set<string>;
        mcp: Set<string>;
      }
    >();
    for (const profile of catalogue?.profiles ?? []) {
      map.set(profile.name, {
        skills: new Set(profile.skills),
        agents: new Set(profile.agents),
        mcp: new Set(profile.mcp),
      });
    }
    return map;
  }, [catalogue]);

  const activePluginSync = localPluginSync ?? externalPluginSync ?? null;
  const pluginSyncSummary = useMemo(
    () =>
      activePluginSync ? summarizeSyncActions(activePluginSync.report) : null,
    [activePluginSync],
  );

  const effectiveAudit = auditReport ?? initialAudit ?? null;
  const sortedAuditFindings = useMemo(
    () =>
      effectiveAudit
        ? sortAuditFindingsBySeverity(effectiveAudit.findings)
        : [],
    [effectiveAudit],
  );
  const sortedImportFindings = useMemo(
    () =>
      importPreview
        ? sortAuditFindingsBySeverity(importPreview.audit.findings)
        : [],
    [importPreview],
  );

  if (!catalogue) {
    return (
      <div className="card empty-state">
        {loading ? "Loading asset catalogue…" : "No catalogue loaded yet."}
      </div>
    );
  }

  async function handleStatusChange(assetPath: string, nextStatus: AssetStatus) {
    const key = `status:${assetPath}`;
    addPendingKey(key);
    try {
      await setAssetStatus(assetPath, nextStatus);
      await onRefresh();
    } catch (err) {
      onError(err);
    } finally {
      removePendingKey(key);
    }
  }

  async function handleProfileToggle(
    profileName: string,
    type: AssetType,
    name: string,
    included: boolean,
  ) {
    const key = `profile:${profileName}:${type}:${name}`;
    addPendingKey(key);
    try {
      await setProfileMembership(profileName, type, name, included);
      await onRefresh();
    } catch (err) {
      onError(err);
    } finally {
      removePendingKey(key);
    }
  }

  async function handleBrowseImportFolder() {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "Select Skill, Agent, MCP, or Plugin Folder",
      });
      if (typeof selected === "string" && selected) {
        setImportSource(selected);
        setImportPreview(null);
        setImportAllowRisky(false);
      }
    } catch (err) {
      onError(err);
    }
  }

  async function handleBrowseImportPack() {
    try {
      const selected = await open({
        directory: false,
        multiple: false,
        title: "Select .perac-pack.json Bundle or Asset File",
        filters: [{ name: "PerAc Packs & Markdown", extensions: ["json", "md"] }],
      });
      if (typeof selected === "string" && selected) {
        setImportSource(selected);
        setImportPreview(null);
        setImportAllowRisky(false);
      }
    } catch (err) {
      onError(err);
    }
  }

  async function handlePreviewImport(e: React.FormEvent) {
    e.preventDefault();
    const trimmedSource = importSource.trim();
    if (!trimmedSource || previewingImport || applyingImport) {
      return;
    }
    setPreviewingImport(true);
    setImportAllowRisky(false);
    try {
      const report = await previewImport({
        source: trimmedSource,
        nameOverride: importName.trim() || null,
        subpath: importSubpath.trim() || null,
        gitRef: importRef.trim() || null,
      });
      setImportPreview(report);
    } catch (err) {
      onError(err);
    } finally {
      setPreviewingImport(false);
    }
  }

  async function handleApplyImport() {
    const trimmedSource = importSource.trim();
    if (!trimmedSource || !importPreview || applyingImport || previewingImport) {
      return;
    }
    if (importPreview.blocked_by_security && !importAllowRisky) {
      return;
    }
    setApplyingImport(true);
    try {
      const report = await applyImport({
        source: trimmedSource,
        nameOverride: importName.trim() || null,
        subpath: importSubpath.trim() || null,
        gitRef: importRef.trim() || null,
        allowRisky: importAllowRisky,
      });
      setImportPreview(report);
      if (report.applied) {
        const firstPath = report.assets[0]?.target_path;
        setImportModalOpen(false);
        setNotice({
          message: `Imported ${report.assets.length} asset(s) into workspace and INDEX.md (${report.assets.map((a) => a.target_path).join(", ")}).`,
          openPath: firstPath,
        });
        await onRefresh();
      }
    } catch (err) {
      onError(err);
    } finally {
      setApplyingImport(false);
    }
  }

  async function handleOpenInEditor(relPath: string) {
    const key = `editor:${relPath}`;
    addPendingKey(key);
    try {
      await openInEditor(relPath);
    } catch (err) {
      onError(err);
    } finally {
      removePendingKey(key);
    }
  }

  async function handleSyncPlugin(pluginName: string, apply: boolean) {
    const key = `plugin-sync:${pluginName}:${apply ? "apply" : "dry"}`;
    addPendingKey(key);
    try {
      const report = await syncPlugin({
        plugin: pluginName,
        target: pluginTarget || null,
        apply,
      });
      setLocalPluginSync({ plugin: pluginName, report });
      onClearExternalPluginSync?.();
      if (apply) {
        await onRefresh();
      }
    } catch (err) {
      onError(err);
    } finally {
      removePendingKey(key);
    }
  }

  function resetAndOpenNewModal() {
    setNewAssetType("skill");
    setNewName("");
    setNewDescription("Use when ");
    setNewHarnesses([...HARNESS_ORDER]);
    setNewWithEval(true);
    setBudgetPreview(null);
    setNewModalOpen(true);
  }

  function handleNewAssetTypeChange(nextType: ScaffoldableAssetType) {
    setNewAssetType(nextType);
    setNewDescription((prev) => nextNewAssetDescription(prev, nextType));
  }

  function toggleNewHarness(harness: string, checked: boolean) {
    setNewHarnesses((prev) =>
      checked
        ? prev.includes(harness)
          ? prev
          : [...prev, harness]
        : prev.filter((h) => h !== harness),
    );
  }

  const trimmedNewName = newName.trim();
  const trimmedNewDesc = newDescription.trim();
  const validName = KEBAB_NAME_RE.test(trimmedNewName);
  const needsUseWhen = newAssetType === "skill" || newAssetType === "agent";
  const hasUseWhenPrefix = /^use\s+when\b/i.test(trimmedNewDesc);
  const canCreateAsset =
    !creatingAsset &&
    validName &&
    trimmedNewDesc.length > 0 &&
    (!needsUseWhen || hasUseWhenPrefix);

  async function handleCreateAssetSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!canCreateAsset) {
      return;
    }
    setCreatingAsset(true);
    try {
      const result: ScaffoldResult = await createAsset({
        assetType: newAssetType,
        name: trimmedNewName,
        description: trimmedNewDesc,
        harnesses: newHarnesses,
        withEval: needsUseWhen ? newWithEval : false,
      });
      setNewModalOpen(false);
      setNotice({
        message: `Scaffolded ${result.path} (${result.entry_file})${result.eval_task ? ` + eval ${result.eval_task}` : ""}.`,
        openPath: result.entry_file,
      });
      await onRefresh();
    } catch (err) {
      onError(err);
    } finally {
      setCreatingAsset(false);
    }
  }

  return (
    <>
      <section className="card" aria-label="Catalogue filters and actions">
        <div className="toolbar">
          <div className="toolbar-group" style={{ flex: 1 }}>
            <input
              type="search"
              className="input input-grow"
              aria-label="Search assets"
              placeholder="Search name, path, or description…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <select
              className="select"
              aria-label="Filter by asset type"
              value={assetType}
              onChange={(e) => setAssetType(e.target.value as AssetType | "all")}
            >
              <option value="all">All types</option>
              <option value="skill">Skills</option>
              <option value="agent">Agents</option>
              <option value="mcp">MCP servers</option>
              <option value="plugin">Plugins</option>
            </select>
            <select
              className="select"
              aria-label="Filter by status"
              value={statusFilter}
              onChange={(e) =>
                setStatusFilter(e.target.value as AssetStatus | "all")
              }
            >
              <option value="all">All statuses</option>
              <option value="active">Active</option>
              <option value="trial">Trial</option>
              <option value="deprecated">Deprecated</option>
            </select>
          </div>
          <div className="toolbar-group">
            <span className="badge badge-neutral">
              {filteredAssets.length} / {catalogue.assets.length} assets
            </span>
            <button
              type="button"
              className="btn"
              onClick={() => {
                const next = !auditOpen;
                setAuditOpen(next);
                if (next && !auditReport) {
                  void handleRunSecurityAudit();
                }
              }}
            >
              {auditOpen ? "Hide Security Audit" : "Security Audit"}
              {effectiveAudit && (
                <span
                  className={`badge badge-${trustGradeTone(effectiveAudit.grade)}`}
                >
                  {effectiveAudit.trust_score}
                </span>
              )}
            </button>
            <button
              type="button"
              className="btn"
              onClick={resetAndOpenImportModal}
            >
              Quarantined Import…
            </button>
            <button
              type="button"
              className="btn btn-primary"
              onClick={resetAndOpenNewModal}
            >
              + New Asset
            </button>
          </div>
        </div>

        {catalogue.collisions.length > 0 && (
          <div className="banner banner-warn" style={{ marginTop: 12 }}>
            <span className="banner-message">
              {catalogue.collisions.length} description collision pair(s)
              detected across active assets. Review highlighted rows to narrow
              routing descriptions.
            </span>
          </div>
        )}

        {notice && (
          <div className="banner banner-success" style={{ marginTop: 12 }}>
            <span className="banner-message">{notice.message}</span>
            <div className="toolbar-group">
              {notice.openPath && (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => void handleOpenInEditor(notice.openPath!)}
                >
                  Open in Editor
                </button>
              )}
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                onClick={() => setNotice(null)}
              >
                Dismiss
              </button>
            </div>
          </div>
        )}
      </section>

      {auditOpen && (
        <section className="card" aria-label="Security Audit">
          <div className="section-header">
            <div>
              <h2 className="section-title">Workspace Security Audit</h2>
              <p className="section-subtitle">
                Deterministic static scan for prompt injection, hidden Unicode,
                destructive shell payloads, and unpinned MCP execution.
              </p>
            </div>
            <div className="toolbar-group">
              {effectiveAudit && (
                <>
                  <span
                    className={`badge badge-${trustGradeTone(effectiveAudit.grade)}`}
                  >
                    Trust {effectiveAudit.trust_score}/100 (Grade{" "}
                    {effectiveAudit.grade})
                  </span>
                  <span className="badge badge-neutral mono">
                    {effectiveAudit.files_scanned} file(s) scanned
                  </span>
                  <span className="badge badge-neutral mono">
                    {effectiveAudit.waived_count} waived
                  </span>
                </>
              )}
              <button
                type="button"
                className="btn btn-sm btn-primary"
                disabled={auditing}
                onClick={() => void handleRunSecurityAudit()}
              >
                {auditing ? "Scanning…" : "Re-scan Security"}
              </button>
            </div>
          </div>

          {!effectiveAudit ? (
            <div className="empty-state">
              {auditing
                ? "Running static security audit…"
                : "Click Re-scan Security to inspect workspace assets."}
            </div>
          ) : sortedAuditFindings.length === 0 ? (
            <div className="empty-state">
              No security findings detected across{" "}
              {effectiveAudit.files_scanned} scanned file(s).
            </div>
          ) : (
            <div className="finding-list">
              {sortedAuditFindings.map((finding, idx) => (
                <article
                  key={`${finding.rule_id}-${finding.path}-${finding.line ?? 0}-${idx}`}
                  className="security-finding-card"
                >
                  <div className="guided-action-top">
                    <div className="toolbar-group">
                      <span className={AUDIT_SEVERITY_BADGE[finding.severity]}>
                        {finding.severity.toUpperCase()}
                      </span>
                      <span className="finding-rule">{finding.rule_id}</span>
                      <span className="badge badge-neutral mono">
                        {finding.line !== null
                          ? `${finding.path}:${finding.line}`
                          : finding.path}
                      </span>
                      {finding.waived && (
                        <span className="badge badge-neutral">waived</span>
                      )}
                    </div>
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => void handleOpenInEditor(finding.path)}
                    >
                      Open File
                    </button>
                  </div>
                  <div className="guided-action-title">{finding.message}</div>
                  {finding.excerpt && (
                    <pre className="diff-block diff-del">{finding.excerpt}</pre>
                  )}
                  <div className="guided-action-reason">
                    <strong>Remediation:</strong> {finding.remediation}
                  </div>
                </article>
              ))}
            </div>
          )}
        </section>
      )}

      {/* Plugin Bundles */}
      <section className="card" aria-label="Plugin Bundles">
        <div className="section-header">
          <div>
            <h2 className="section-title">Plugin Bundles</h2>
            <p className="section-subtitle">
              Curated collections of skills, agents, and MCP servers with
              per-bundle harness sync.
            </p>
          </div>
          <div className="toolbar-group">
            <label className="control-label" htmlFor="plugin-sync-target">
              Target
            </label>
            <select
              id="plugin-sync-target"
              className="select"
              value={pluginTarget}
              onChange={(e) =>
                setPluginTarget(e.target.value as HarnessKind | "")
              }
            >
              <option value="">All harnesses</option>
              {HARNESS_ORDER.map((h) => (
                <option key={h} value={h}>
                  {h}
                </option>
              ))}
            </select>
            <span className="badge badge-neutral">
              {catalogue.plugins.length} bundle(s)
            </span>
          </div>
        </div>

        {catalogue.plugins.length === 0 ? (
          <div className="empty-state">
            No plugin bundles found under plugins/*/plugin.json.
          </div>
        ) : (
          <div className="plugin-grid">
            {catalogue.plugins.map((plugin) => {
              const dryBusy = pendingKeys.has(
                `plugin-sync:${plugin.name}:dry`,
              );
              const applyBusy = pendingKeys.has(
                `plugin-sync:${plugin.name}:apply`,
              );
              const manifestPath = `${plugin.path}/plugin.json`;
              const manifestBusy = pendingKeys.has(`editor:${manifestPath}`);
              return (
                <article key={plugin.name} className="plugin-card">
                  <div className="plugin-card-head">
                    <div className="toolbar-group">
                      <span className="asset-name">{plugin.name}</span>
                      {plugin.version && (
                        <span className="badge badge-neutral mono">
                          v{plugin.version}
                        </span>
                      )}
                      <span
                        className={
                          plugin.valid ? "badge badge-ok" : "badge badge-err"
                        }
                      >
                        {plugin.valid
                          ? "valid"
                          : `missing (${plugin.missing_entries.length})`}
                      </span>
                    </div>
                    <span className={STATUS_BADGE[plugin.status]}>
                      {plugin.status}
                    </span>
                  </div>

                  <p className="plugin-desc">
                    {plugin.description || "No description provided."}
                  </p>

                  <div className="chip-row">
                    <span className="metric-chip">
                      {plugin.skills.length} skill(s)
                    </span>
                    <span className="metric-chip">
                      {plugin.agents.length} agent(s)
                    </span>
                    <span className="metric-chip">
                      {plugin.mcp.length} mcp
                    </span>
                    {plugin.harnesses.map((h) => (
                      <span key={h} className="badge badge-neutral">
                        {h}
                      </span>
                    ))}
                  </div>

                  {!plugin.valid && plugin.missing_entries.length > 0 && (
                    <div className="banner banner-error">
                      <span className="banner-message mono">
                        Missing: {plugin.missing_entries.join(", ")}
                      </span>
                    </div>
                  )}

                  <div className="harness-card-actions">
                    <button
                      type="button"
                      className="btn btn-sm"
                      disabled={dryBusy || applyBusy}
                      onClick={() => void handleSyncPlugin(plugin.name, false)}
                    >
                      {dryBusy ? "Previewing…" : "Preview Sync"}
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm btn-primary"
                      disabled={dryBusy || applyBusy || !plugin.valid}
                      onClick={() => void handleSyncPlugin(plugin.name, true)}
                    >
                      {applyBusy ? "Syncing…" : "Sync Bundle"}
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm btn-ghost"
                      disabled={manifestBusy}
                      onClick={() => void handleOpenInEditor(manifestPath)}
                    >
                      Manifest
                    </button>
                  </div>
                </article>
              );
            })}
          </div>
        )}

        {activePluginSync && pluginSyncSummary && (
          <div className="plugin-sync-output">
            <div className="section-header" style={{ marginBottom: 8 }}>
              <div className="toolbar-group">
                <strong>
                  Plugin Sync{" "}
                  {pluginSyncSummary.mode === "applied"
                    ? "Applied"
                    : "Dry-Run Preview"}
                  : <span className="mono">{activePluginSync.plugin}</span>
                </strong>
                <span
                  className={
                    pluginSyncSummary.mode === "applied"
                      ? "badge badge-ok"
                      : "badge badge-info"
                  }
                >
                  {pluginSyncSummary.mode === "applied"
                    ? `${pluginSyncSummary.applied} applied · ${pluginSyncSummary.skipped} skipped`
                    : `${pluginSyncSummary.planned} planned · ${pluginSyncSummary.skipped} skipped`}
                </span>
              </div>
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                onClick={() => {
                  setLocalPluginSync(null);
                  onClearExternalPluginSync?.();
                }}
              >
                Dismiss
              </button>
            </div>
            {pluginSyncSummary.actionable.length === 0 ? (
              <div className="empty-state">
                All {pluginSyncSummary.total} plugin target link(s) are already
                up to date.
              </div>
            ) : (
              <div className="table-scroll">
                <table className="action-table">
                  <thead>
                    <tr>
                      <th>Harness</th>
                      <th>Asset</th>
                      <th>Action</th>
                      <th>State</th>
                    </tr>
                  </thead>
                  <tbody>
                    {pluginSyncSummary.actionable.map((item, idx) => (
                      <tr key={`${item.harness}-${item.asset}-${idx}`}>
                        <td>{item.harness}</td>
                        <td className="mono">{item.asset}</td>
                        <td>{item.action}</td>
                        <td>
                          <span
                            className={
                              item.applied ? "badge badge-ok" : "badge badge-info"
                            }
                          >
                            {item.applied ? "applied" : "planned"}
                          </span>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        )}
      </section>

      {filteredAssets.length === 0 ? (
        <div className="card empty-state">
          No assets match the current search or filter criteria.
        </div>
      ) : (
        <section className="catalogue-list" aria-label="Catalogue assets">
          {filteredAssets.map((asset) => {
            const collisions = collisionsByPath.get(asset.path) ?? [];
            const statusBusy = pendingKeys.has(`status:${asset.path}`);
            const editorBusy = pendingKeys.has(`editor:${asset.path}`);
            return (
              <article key={asset.path} className="card asset-card">
                <div>
                  <div className="asset-head">
                    <span className="asset-name">{asset.name}</span>
                    <span className="badge badge-info">{asset.assetType}</span>
                    <span className={STATUS_BADGE[asset.status]}>
                      {asset.status}
                    </span>
                    <span className="badge badge-neutral mono">
                      {asset.tokens} tok
                    </span>
                    {collisions.length > 0 && (
                      <span
                        className="badge badge-warn"
                        title={collisions
                          .map(
                            (c) =>
                              `${c.peer} (${Math.round(c.similarity * 100)}%)`,
                          )
                          .join(", ")}
                      >
                        Overlap ({collisions.length}):{" "}
                        {collisions
                          .map(
                            (c) =>
                              `${c.peer} ${Math.round(c.similarity * 100)}%`,
                          )
                          .join(", ")}
                      </span>
                    )}
                  </div>
                  <div className="asset-path">{asset.path}</div>
                  <p className="asset-desc">
                    {asset.description || "No description provided."}
                  </p>
                  <div className="asset-meta">
                    <span className="control-label">Harnesses:</span>
                    {asset.harnesses.length === 0 ? (
                      <span className="badge badge-neutral">all harnesses</span>
                    ) : (
                      asset.harnesses.map((h) => (
                        <span key={h} className="badge badge-neutral">
                          {h}
                        </span>
                      ))
                    )}
                  </div>
                </div>

                <div className="asset-controls">
                  <div className="control-row">
                    <label
                      className="control-label"
                      htmlFor={`status-${asset.path}`}
                    >
                      Lifecycle status
                    </label>
                    <select
                      id={`status-${asset.path}`}
                      className="select"
                      value={asset.status}
                      disabled={statusBusy}
                      onChange={(e) =>
                        void handleStatusChange(
                          asset.path,
                          e.target.value as AssetStatus,
                        )
                      }
                    >
                      <option value="active">active</option>
                      <option value="trial">trial</option>
                      <option value="deprecated">deprecated</option>
                    </select>
                  </div>

                  <div>
                    <div
                      className="control-label"
                      style={{ marginBottom: 6 }}
                    >
                      Profiles
                    </div>
                    {asset.assetType === "plugin" ? (
                      <span style={{ fontSize: 12, color: "var(--text-soft)" }}>
                        Plugins cannot be assigned to profiles.
                      </span>
                    ) : catalogue.profiles.length === 0 ? (
                      <span style={{ fontSize: 12, color: "var(--text-soft)" }}>
                        No profiles configured.
                      </span>
                    ) : (
                      <div className="profile-checks">
                        {catalogue.profiles.map((profile) => {
                          const membership = profileMembershipByName.get(
                            profile.name,
                          );
                          const setForType =
                            asset.assetType === "skill"
                              ? membership?.skills
                              : asset.assetType === "agent"
                                ? membership?.agents
                                : asset.assetType === "mcp"
                                  ? membership?.mcp
                                  : undefined;
                          const checked = Boolean(
                            setForType &&
                              (setForType.has("*") ||
                                setForType.has(asset.name)),
                          );
                          const toggleKey = `profile:${profile.name}:${asset.assetType}:${asset.name}`;
                          return (
                            <label
                              key={profile.name}
                              className="checkbox-pill"
                              title={profile.description ?? profile.name}
                            >
                              <input
                                type="checkbox"
                                checked={checked}
                                disabled={pendingKeys.has(toggleKey)}
                                onChange={(e) =>
                                  void handleProfileToggle(
                                    profile.name,
                                    asset.assetType,
                                    asset.name,
                                    e.target.checked,
                                  )
                                }
                              />
                              <span>{profile.name}</span>
                            </label>
                          );
                        })}
                      </div>
                    )}
                  </div>

                  <div className="control-row">
                    <span />
                    <button
                      type="button"
                      className="btn btn-sm"
                      disabled={editorBusy}
                      onClick={() => void handleOpenInEditor(asset.path)}
                    >
                      {editorBusy ? "Opening…" : "Open in Editor"}
                    </button>
                  </div>
                </div>
              </article>
            );
          })}
        </section>
      )}

      {/* Quarantined Import Modal */}
      {importModalOpen && (
        <div
          className="modal-backdrop"
          role="presentation"
          onClick={(e) => {
            if (
              e.target === e.currentTarget &&
              !previewingImport &&
              !applyingImport
            ) {
              setImportModalOpen(false);
            }
          }}
        >
          <div
            className="modal-card modal-card-wide"
            role="dialog"
            aria-modal="true"
            aria-labelledby="quarantined-import-title"
          >
            <div className="modal-header">
              <div>
                <h2 id="quarantined-import-title" className="section-title">
                  Quarantined Asset &amp; Pack Import
                </h2>
                <p className="section-subtitle">
                  Stages external skills, agents, MCP manifests,{" "}
                  <code className="mono">.perac-pack.json</code> bundles, or
                  Git repos in temporary quarantine and runs security, budget,
                  and routing checks before install.
                </p>
              </div>
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                disabled={previewingImport || applyingImport}
                onClick={() => setImportModalOpen(false)}
              >
                Close
              </button>
            </div>

            <form
              className="modal-form"
              onSubmit={(e) => void handlePreviewImport(e)}
            >
              <div className="field-stack">
                <label className="control-label" htmlFor="import-source-input">
                  Source (local path,{" "}
                  <code className="mono">.perac-pack.json</code>, Git URL, or{" "}
                  <code className="mono">github:owner/repo</code>)
                </label>
                <div className="toolbar-group">
                  <input
                    id="import-source-input"
                    type="text"
                    className="input input-grow mono"
                    value={importSource}
                    disabled={previewingImport || applyingImport}
                    onChange={(e) => {
                      setImportSource(e.target.value);
                      setImportPreview(null);
                      setImportAllowRisky(false);
                    }}
                    placeholder="github:owner/repo or C:/path/to/skill"
                  />
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={previewingImport || applyingImport}
                    onClick={() => void handleBrowseImportFolder()}
                  >
                    Browse Folder…
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={previewingImport || applyingImport}
                    onClick={() => void handleBrowseImportPack()}
                  >
                    Browse File…
                  </button>
                </div>
              </div>

              <div className="three-col-grid">
                <div className="field-stack">
                  <label className="control-label" htmlFor="import-name-input">
                    Name Override (optional)
                  </label>
                  <input
                    id="import-name-input"
                    type="text"
                    className="input mono"
                    value={importName}
                    disabled={previewingImport || applyingImport}
                    onChange={(e) => {
                      setImportName(e.target.value);
                      setImportPreview(null);
                      setImportAllowRisky(false);
                    }}
                    placeholder="kebab-case-name"
                  />
                </div>
                <div className="field-stack">
                  <label
                    className="control-label"
                    htmlFor="import-subpath-input"
                  >
                    Subpath (optional)
                  </label>
                  <input
                    id="import-subpath-input"
                    type="text"
                    className="input mono"
                    value={importSubpath}
                    disabled={previewingImport || applyingImport}
                    onChange={(e) => {
                      setImportSubpath(e.target.value);
                      setImportPreview(null);
                      setImportAllowRisky(false);
                    }}
                    placeholder="skills/my-skill"
                  />
                </div>
                <div className="field-stack">
                  <label className="control-label" htmlFor="import-ref-input">
                    Git Ref (optional)
                  </label>
                  <input
                    id="import-ref-input"
                    type="text"
                    className="input mono"
                    value={importRef}
                    disabled={previewingImport || applyingImport}
                    onChange={(e) => {
                      setImportRef(e.target.value);
                      setImportPreview(null);
                      setImportAllowRisky(false);
                    }}
                    placeholder="main or v1.0.0"
                  />
                </div>
              </div>

              <div className="toolbar">
                <span className="section-subtitle">
                  Step 1 runs in read-only quarantine without modifying your
                  workspace.
                </span>
                <button
                  type="submit"
                  className="btn btn-primary"
                  disabled={
                    !importSource.trim() || previewingImport || applyingImport
                  }
                >
                  {previewingImport ? "Auditing…" : "Preview & Audit"}
                </button>
              </div>
            </form>

            {importPreview && (
              <div className="preview-box import-preview-stack">
                <div className="toolbar">
                  <div className="toolbar-group">
                    <strong>Quarantine Audit Results</strong>
                    <span
                      className={`badge badge-${trustGradeTone(importPreview.audit.grade)}`}
                    >
                      Trust {importPreview.audit.trust_score}/100 (Grade{" "}
                      {importPreview.audit.grade})
                    </span>
                    <span className="badge badge-neutral">
                      {importPreview.assets.length} asset(s)
                    </span>
                    <span
                      className={
                        importPreview.new_collisions.length > 0
                          ? "badge badge-warn"
                          : "badge badge-ok"
                      }
                    >
                      {importPreview.new_collisions.length} new collision(s)
                    </span>
                    {importPreview.route_accuracy_before !== null &&
                      importPreview.route_accuracy_after !== null && (
                        <span className="badge badge-info mono">
                          Route:{" "}
                          {Math.round(
                            importPreview.route_accuracy_before * 100,
                          )}
                          % &rarr;{" "}
                          {Math.round(importPreview.route_accuracy_after * 100)}
                          %
                        </span>
                      )}
                  </div>
                </div>

                {importPreview.warnings.map((warn, idx) => (
                  <div key={`imp-warn-${idx}`} className="banner banner-warn">
                    <span className="banner-message">{warn}</span>
                  </div>
                ))}

                {importPreview.blocked_by_security && (
                  <div className="banner banner-error" role="alert">
                    <span className="banner-message">
                      Blocked by security gate: Critical security findings were
                      detected in the staged import. Review findings below or
                      explicitly check{" "}
                      <code className="mono">--allow-risky</code> to override.
                    </span>
                  </div>
                )}

                {importPreview.assets.length > 0 && (
                  <div className="finding-list">
                    {importPreview.assets.map((asset) => (
                      <div
                        key={`${asset.asset_type}:${asset.target_path}`}
                        className="security-finding-card"
                      >
                        <div className="toolbar-group">
                          <span className="badge badge-info">
                            {asset.asset_type}
                          </span>
                          <span className="asset-name">{asset.name}</span>
                          <span className="badge badge-neutral mono">
                            {asset.target_path}
                          </span>
                          <span className="badge badge-neutral mono">
                            +{asset.token_delta} tok
                          </span>
                        </div>
                        {asset.normalized_notes.length > 0 && (
                          <div className="guided-action-reason">
                            Normalization:{" "}
                            {asset.normalized_notes.join(" · ")}
                          </div>
                        )}
                      </div>
                    ))}
                  </div>
                )}

                {importPreview.new_collisions.length > 0 && (
                  <div className="finding-list">
                    {importPreview.new_collisions.map((c) => (
                      <div key={`${c.a}::${c.b}`} className="finding-row">
                        <span className="badge badge-warn">
                          {Math.round(c.similarity * 100)}%
                        </span>
                        <span className="finding-msg mono">
                          Collision: {c.a} &harr; {c.b}
                        </span>
                      </div>
                    ))}
                  </div>
                )}

                {sortedImportFindings.length > 0 && (
                  <div className="finding-list">
                    {sortedImportFindings.map((finding, idx) => (
                      <div
                        key={`imp-find-${finding.rule_id}-${idx}`}
                        className="security-finding-card"
                      >
                        <div className="toolbar-group">
                          <span
                            className={AUDIT_SEVERITY_BADGE[finding.severity]}
                          >
                            {finding.severity.toUpperCase()}
                          </span>
                          <span className="finding-rule">{finding.rule_id}</span>
                          <span className="badge badge-neutral mono">
                            {finding.line !== null
                              ? `${finding.path}:${finding.line}`
                              : finding.path}
                          </span>
                        </div>
                        <div className="guided-action-title">
                          {finding.message}
                        </div>
                        <div className="guided-action-reason">
                          {finding.remediation}
                        </div>
                      </div>
                    ))}
                  </div>
                )}

                {importPreview.blocked_by_security && (
                  <label
                    className="checkbox-pill"
                    style={{ width: "fit-content" }}
                  >
                    <input
                      type="checkbox"
                      checked={importAllowRisky}
                      disabled={applyingImport}
                      onChange={(e) => setImportAllowRisky(e.target.checked)}
                    />
                    <span>
                      Allow risky install (<code className="mono">--allow-risky</code>)
                    </span>
                  </label>
                )}

                <div className="modal-footer">
                  <button
                    type="button"
                    className="btn"
                    disabled={previewingImport || applyingImport}
                    onClick={() => setImportModalOpen(false)}
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    className="btn btn-primary"
                    disabled={
                      applyingImport ||
                      previewingImport ||
                      importPreview.assets.length === 0 ||
                      (importPreview.blocked_by_security && !importAllowRisky)
                    }
                    onClick={() => void handleApplyImport()}
                  >
                    {applyingImport
                      ? "Installing…"
                      : `Install Asset(s) (${importPreview.assets.length})`}
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {/* + New Asset Modal */}
      {newModalOpen && (
        <div
          className="modal-backdrop"
          role="presentation"
          onClick={(e) => {
            if (e.target === e.currentTarget && !creatingAsset) {
              setNewModalOpen(false);
            }
          }}
        >
          <div
            className="modal-card"
            role="dialog"
            aria-modal="true"
            aria-labelledby="new-asset-modal-title"
          >
            <div className="modal-header">
              <div>
                <h2 id="new-asset-modal-title" className="section-title">
                  Scaffold New Workspace Asset
                </h2>
                <p className="section-subtitle">
                  Creates a check-clean asset, updates INDEX.md, and previews
                  live standing context cost &amp; trigger overlap.
                </p>
              </div>
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                disabled={creatingAsset}
                onClick={() => setNewModalOpen(false)}
              >
                Close
              </button>
            </div>

            <form
              className="modal-form"
              onSubmit={(e) => void handleCreateAssetSubmit(e)}
            >
              <div className="two-col-grid">
                <div className="field-stack">
                  <label className="control-label" htmlFor="new-asset-type">
                    Asset Type
                  </label>
                  <select
                    id="new-asset-type"
                    className="select"
                    value={newAssetType}
                    disabled={creatingAsset}
                    onChange={(e) =>
                      handleNewAssetTypeChange(
                        e.target.value as ScaffoldableAssetType,
                      )
                    }
                  >
                    <option value="skill">Skill (skills/&lt;name&gt;/SKILL.md)</option>
                    <option value="agent">Agent (agents/&lt;name&gt;.md)</option>
                    <option value="plugin">Plugin (plugins/&lt;name&gt;/plugin.json)</option>
                  </select>
                </div>

                <div className="field-stack">
                  <label className="control-label" htmlFor="new-asset-name">
                    Name (kebab-case)
                  </label>
                  <input
                    id="new-asset-name"
                    type="text"
                    className="input mono"
                    value={newName}
                    disabled={creatingAsset}
                    onChange={(e) => setNewName(e.target.value)}
                    placeholder="e.g., api-contract-check"
                  />
                  {trimmedNewName.length > 0 && !validName && (
                    <span className="field-hint-err">
                      Use lowercase letters, numbers, and hyphens only (^[a-z0-9][a-z0-9-]*$).
                    </span>
                  )}
                </div>
              </div>

              <div className="field-stack">
                <label className="control-label" htmlFor="new-asset-desc">
                  Description{" "}
                  {needsUseWhen && (
                    <span className="field-hint">
                      (must start with &ldquo;Use when …&rdquo;)
                    </span>
                  )}
                </label>
                <textarea
                  id="new-asset-desc"
                  rows={3}
                  className="input textarea"
                  value={newDescription}
                  disabled={creatingAsset}
                  onChange={(e) => setNewDescription(e.target.value)}
                  placeholder={
                    needsUseWhen
                      ? "Use when reviewing API payloads or backward compatibility before release…"
                      : "Describe what this plugin bundle provides…"
                  }
                />
                {needsUseWhen &&
                  trimmedNewDesc.length > 0 &&
                  !hasUseWhenPrefix && (
                    <span className="field-hint-err">
                      Skill and agent descriptions must begin with &ldquo;Use when&rdquo;.
                    </span>
                  )}
              </div>

              <div className="field-stack">
                <span className="control-label">Target Harnesses</span>
                <div className="profile-checks">
                  {HARNESS_ORDER.map((h) => (
                    <label key={h} className="checkbox-pill">
                      <input
                        type="checkbox"
                        checked={newHarnesses.includes(h)}
                        disabled={creatingAsset}
                        onChange={(e) => toggleNewHarness(h, e.target.checked)}
                      />
                      <span>{h}</span>
                    </label>
                  ))}
                </div>
              </div>

              {needsUseWhen && (
                <label className="checkbox-pill" style={{ width: "fit-content" }}>
                  <input
                    type="checkbox"
                    checked={newWithEval}
                    disabled={creatingAsset}
                    onChange={(e) => setNewWithEval(e.target.checked)}
                  />
                  <span>
                    Generate starter eval task &amp; routing test case (otherwise adds{" "}
                    <code className="mono">evals: none</code> waiver)
                  </span>
                </label>
              )}

              {/* Live Budget & Collision Preview */}
              <div className="preview-box" aria-live="polite">
                <div className="toolbar">
                  <span className="control-label">
                    Live Standing Context &amp; Overlap Preview
                  </span>
                  <div className="toolbar-group">
                    {loadingPreview && (
                      <span className="badge badge-neutral">Estimating…</span>
                    )}
                    <span className="badge badge-info mono">
                      {budgetPreview ? `${budgetPreview.tokens} tok` : "0 tok"}
                    </span>
                    <span
                      className={
                        budgetPreview && budgetPreview.collisions.length > 0
                          ? "badge badge-warn"
                          : "badge badge-ok"
                      }
                    >
                      {budgetPreview
                        ? `${budgetPreview.collisions.length} collision(s)`
                        : "0 collision(s)"}
                    </span>
                  </div>
                </div>
                {budgetPreview && budgetPreview.collisions.length > 0 && (
                  <div className="collision-list" style={{ marginTop: 8 }}>
                    {budgetPreview.collisions.map((c) => (
                      <div key={`${c.a}-${c.b}`} className="finding-row">
                        <span className="badge badge-warn">
                          {Math.round(c.similarity * 100)}%
                        </span>
                        <span className="finding-msg mono">
                          Overlaps with {c.b} — consider adding distinct trigger
                          terms.
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </div>

              <div className="modal-footer">
                <button
                  type="button"
                  className="btn"
                  disabled={creatingAsset}
                  onClick={() => setNewModalOpen(false)}
                >
                  Cancel
                </button>
                <button
                  type="submit"
                  className="btn btn-primary"
                  disabled={!canCreateAsset}
                >
                  {creatingAsset
                    ? "Scaffolding…"
                    : `Create ${newAssetType}`}
                </button>
              </div>
            </form>
          </div>
        </div>
      )}
    </>
  );
}
