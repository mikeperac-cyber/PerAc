import { useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  HARNESS_ORDER,
  createAsset,
  filterCatalogueAssets,
  importSkill,
  openInEditor,
  previewAssetBudget,
  setAssetStatus,
  setProfileMembership,
  summarizeSyncActions,
  syncPlugin,
  type AssetBudgetPreviewDto,
  type AssetStatus,
  type AssetType,
  type CatalogueDto,
  type Collision,
  type HarnessKind,
  type ScaffoldResult,
  type SyncReport,
} from "../api";
import {
  nextNewAssetDescription,
  type ScaffoldableAssetType,
} from "./viewHelpers";

interface CatalogueProps {
  catalogue: CatalogueDto | null;
  loading: boolean;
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

const KEBAB_NAME_RE = /^[a-z0-9][a-z0-9-]*$/;

export function CatalogueView({
  catalogue,
  loading,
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
  const [importing, setImporting] = useState(false);
  const [notice, setNotice] = useState<{
    message: string;
    openPath?: string;
  } | null>(null);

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

  async function handleImportSkill() {
    setImporting(true);
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "Select Skill Folder (must contain SKILL.md)",
      });
      if (typeof selected !== "string" || !selected) {
        return;
      }
      const importedRel = await importSkill(selected);
      setNotice({
        message: `Imported ${importedRel} into workspace and INDEX.md.`,
        openPath: importedRel,
      });
      await onRefresh();
    } catch (err) {
      onError(err);
    } finally {
      setImporting(false);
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
              disabled={importing}
              onClick={() => void handleImportSkill()}
            >
              {importing ? "Importing…" : "Import Skill…"}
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
