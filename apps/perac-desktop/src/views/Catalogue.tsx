import { useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  filterCatalogueAssets,
  importSkill,
  openInEditor,
  profileIncludesAsset,
  setAssetStatus,
  setProfileMembership,
  type AssetStatus,
  type AssetType,
  type CatalogueDto,
  type Collision,
} from "../api";

interface CatalogueProps {
  catalogue: CatalogueDto | null;
  loading: boolean;
  onRefresh: () => Promise<void>;
  onError: (err: unknown) => void;
}

const STATUS_BADGE: Record<AssetStatus, string> = {
  active: "badge badge-ok",
  trial: "badge badge-warn",
  deprecated: "badge badge-neutral",
};

export function CatalogueView({
  catalogue,
  loading,
  onRefresh,
  onError,
}: CatalogueProps) {
  const [query, setQuery] = useState("");
  const [assetType, setAssetType] = useState<AssetType | "all">("all");
  const [statusFilter, setStatusFilter] = useState<AssetStatus | "all">("all");
  const [pendingKey, setPendingKey] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const [importNotice, setImportNotice] = useState<string | null>(null);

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

  if (!catalogue) {
    return (
      <div className="card empty-state">
        {loading ? "Loading asset catalogue…" : "No catalogue loaded yet."}
      </div>
    );
  }

  async function handleStatusChange(assetPath: string, nextStatus: AssetStatus) {
    const key = `status:${assetPath}`;
    setPendingKey(key);
    try {
      await setAssetStatus(assetPath, nextStatus);
      await onRefresh();
    } catch (err) {
      onError(err);
    } finally {
      setPendingKey(null);
    }
  }

  async function handleProfileToggle(
    profileName: string,
    type: AssetType,
    name: string,
    included: boolean,
  ) {
    const key = `profile:${profileName}:${type}:${name}`;
    setPendingKey(key);
    try {
      await setProfileMembership(profileName, type, name, included);
      await onRefresh();
    } catch (err) {
      onError(err);
    } finally {
      setPendingKey(null);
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
      setImportNotice(`Imported ${importedRel} into workspace and INDEX.md.`);
      await onRefresh();
    } catch (err) {
      onError(err);
    } finally {
      setImporting(false);
    }
  }

  async function handleOpenInEditor(relPath: string) {
    const key = `editor:${relPath}`;
    setPendingKey(key);
    try {
      await openInEditor(relPath);
    } catch (err) {
      onError(err);
    } finally {
      setPendingKey(null);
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
              className="btn btn-primary"
              disabled={importing}
              onClick={() => void handleImportSkill()}
            >
              {importing ? "Importing…" : "Import Skill…"}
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

        {importNotice && (
          <div className="banner banner-success" style={{ marginTop: 12 }}>
            <span className="banner-message">{importNotice}</span>
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              onClick={() => setImportNotice(null)}
            >
              Dismiss
            </button>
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
            const statusBusy = pendingKey === `status:${asset.path}`;
            const editorBusy = pendingKey === `editor:${asset.path}`;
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
                          const checked = profileIncludesAsset(profile, asset);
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
                                disabled={pendingKey === toggleKey}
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
    </>
  );
}
