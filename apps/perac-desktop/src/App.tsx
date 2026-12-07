import { useCallback, useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  deriveHealthSnapshot,
  formatErrorMessage,
  getOverview,
  getSettings,
  getWorkspaceStatus,
  initWorkspace,
  isUninitialized,
  listCatalogue,
  onHealthUpdated,
  selectWorkspace,
  type AppSettings,
  type CatalogueDto,
  type HealthSnapshot,
  type OverviewDto,
  type WorkspaceStatus,
} from "./api";
import { CatalogueView } from "./views/Catalogue";
import { OverviewView } from "./views/Overview";
import { RoutingEvalsView } from "./views/RoutingEvals";
import { UsagePruneView } from "./views/UsagePrune";
import {
  createSingleFlightRunner,
  type SingleFlightRunner,
} from "./views/viewHelpers";

type NavTab = "overview" | "catalogue" | "routing" | "usage";

export function App() {
  const [tab, setTab] = useState<NavTab>("overview");
  const [workspaceStatus, setWorkspaceStatus] =
    useState<WorkspaceStatus | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [overview, setOverview] = useState<OverviewDto | null>(null);
  const [catalogue, setCatalogue] = useState<CatalogueDto | null>(null);
  const [health, setHealth] = useState<HealthSnapshot | null>(null);

  const [booting, setBooting] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [onboardingPath, setOnboardingPath] = useState("");
  const [useStarter, setUseStarter] = useState(true);
  const [initializing, setInitializing] = useState(false);

  const mountedRef = useRef(true);
  const workspaceStatusRef = useRef<WorkspaceStatus | null>(null);
  const workspaceEpochRef = useRef(0);
  const refreshRunnerRef = useRef<SingleFlightRunner<number | null> | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const reportError = useCallback((err: unknown) => {
    setError(formatErrorMessage(err));
  }, []);

  const refreshWorkspaceData = useCallback(
    (budgetLimitOverride?: number | null) => {
      if (!refreshRunnerRef.current) {
        refreshRunnerRef.current = createSingleFlightRunner<number | null>(
          async (limitOverride) => {
            const epoch = workspaceEpochRef.current;
            setRefreshing(true);
            try {
              const [nextSettings, nextOverview, nextCatalogue] =
                await Promise.all([
                  getSettings(),
                  getOverview(),
                  listCatalogue(),
                ]);
              if (
                !mountedRef.current ||
                epoch !== workspaceEpochRef.current ||
                workspaceStatusRef.current?.kind !== "ready"
              ) {
                return;
              }
              setSettings(nextSettings);
              setOverview(nextOverview);
              setCatalogue(nextCatalogue);
              const limit =
                limitOverride !== undefined
                  ? limitOverride
                  : nextSettings.budgetLimit;
              setHealth(deriveHealthSnapshot(nextOverview, limit));
            } catch (err) {
              if (mountedRef.current && epoch === workspaceEpochRef.current) {
                reportError(err);
              }
            } finally {
              if (mountedRef.current) {
                setRefreshing(false);
              }
            }
          },
          () =>
            mountedRef.current &&
            workspaceStatusRef.current?.kind === "ready",
        );
      }
      return refreshRunnerRef.current.trigger(budgetLimitOverride);
    },
    [reportError],
  );

  useEffect(() => {
    let cancelled = false;
    async function bootstrap() {
      setBooting(true);
      try {
        const [status, loadedSettings] = await Promise.all([
          getWorkspaceStatus(),
          getSettings(),
        ]);
        if (cancelled) {
          return;
        }
        workspaceEpochRef.current += 1;
        workspaceStatusRef.current = status;
        setWorkspaceStatus(status);
        setSettings(loadedSettings);
        if (isUninitialized(status)) {
          setOnboardingPath(status.suggestedPath);
        } else {
          await refreshWorkspaceData(loadedSettings.budgetLimit);
        }
      } catch (err) {
        if (!cancelled) {
          reportError(err);
        }
      } finally {
        if (!cancelled) {
          setBooting(false);
        }
      }
    }
    void bootstrap();
    return () => {
      cancelled = true;
    };
  }, [refreshWorkspaceData, reportError]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    onHealthUpdated((snapshot) => {
      if (!active) {
        return;
      }
      setHealth(snapshot);
      if (workspaceStatusRef.current?.kind === "ready") {
        void refreshWorkspaceData();
      }
    })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {
        // Event listener setup is a no-op outside a live Tauri webview.
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [refreshWorkspaceData]);

  async function applyWorkspaceStatus(nextStatus: WorkspaceStatus) {
    workspaceEpochRef.current += 1;
    workspaceStatusRef.current = nextStatus;
    setWorkspaceStatus(nextStatus);
    if (isUninitialized(nextStatus)) {
      setOnboardingPath(nextStatus.suggestedPath);
      setOverview(null);
      setCatalogue(null);
      setHealth(null);
    } else {
      await refreshWorkspaceData();
    }
  }

  async function handleBrowseOnboarding() {
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        title: "Choose PerAc Workspace Folder",
      });
      if (typeof picked === "string" && picked) {
        setOnboardingPath(picked);
      }
    } catch (err) {
      reportError(err);
    }
  }

  async function handleInitializeWorkspace(e: React.FormEvent) {
    e.preventDefault();
    setInitializing(true);
    setError(null);
    try {
      const nextStatus = await initWorkspace(onboardingPath, useStarter);
      await applyWorkspaceStatus(nextStatus);
    } catch (err) {
      reportError(err);
    } finally {
      setInitializing(false);
    }
  }

  async function handleSwitchWorkspace() {
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        title: "Select PerAc Workspace Directory",
      });
      if (typeof picked !== "string" || !picked) {
        return;
      }
      setError(null);
      const nextStatus = await selectWorkspace(picked);
      await applyWorkspaceStatus(nextStatus);
    } catch (err) {
      reportError(err);
    }
  }

  if (booting && !workspaceStatus) {
    return (
      <div className="onboarding-wrap">
        <div className="card onboarding-card">
          <h1>PerAc</h1>
          <p className="section-subtitle">Connecting to workspace…</p>
        </div>
      </div>
    );
  }

  if (isUninitialized(workspaceStatus)) {
    return (
      <div className="onboarding-wrap">
        <div className="card onboarding-card">
          <div className="brand-group">
            <span className="brand-mark">P</span>
            <div>
              <h1>Set up your PerAc workspace</h1>
              <p className="section-subtitle">
                No initialized PerAc workspace was found at the configured
                location. Create a new workspace or open an existing directory.
              </p>
            </div>
          </div>

          {error && (
            <div className="banner banner-error" role="alert">
              <span className="banner-message">{error}</span>
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                onClick={() => setError(null)}
              >
                Dismiss
              </button>
            </div>
          )}

          <form onSubmit={(e) => void handleInitializeWorkspace(e)}>
            <div className="field-stack">
              <label className="control-label" htmlFor="onboarding-path">
                Workspace directory
              </label>
              <div className="toolbar-group">
                <input
                  id="onboarding-path"
                  type="text"
                  className="input input-grow mono"
                  value={onboardingPath}
                  onChange={(e) => setOnboardingPath(e.target.value)}
                  placeholder="~/.perac"
                />
                <button
                  type="button"
                  className="btn"
                  disabled={initializing}
                  onClick={() => void handleBrowseOnboarding()}
                >
                  Browse…
                </button>
              </div>
            </div>

            <label
              className="checkbox-pill"
              style={{ marginTop: 12, width: "fit-content" }}
            >
              <input
                type="checkbox"
                checked={useStarter}
                onChange={(e) => setUseStarter(e.target.checked)}
              />
              <span>
                Include starter skills, agent, profiles &amp; eval fixtures
              </span>
            </label>

            <div className="toolbar" style={{ marginTop: 18 }}>
              <button
                type="button"
                className="btn"
                disabled={initializing}
                onClick={() => void handleSwitchWorkspace()}
              >
                Open Existing Folder…
              </button>
              <button
                type="submit"
                className="btn btn-primary"
                disabled={initializing || !onboardingPath.trim()}
              >
                {initializing
                  ? "Initializing…"
                  : useStarter
                    ? "Create Starter Workspace"
                    : "Initialize Empty Workspace"}
              </button>
            </div>
          </form>
        </div>
      </div>
    );
  }

  const workspacePath =
    workspaceStatus?.kind === "ready"
      ? workspaceStatus.path
      : settings?.workspacePath ?? "";

  const healthBadgeClass = health
    ? `badge badge-${health.level}`
    : "badge badge-neutral";

  return (
    <div className="app-shell">
      <header className="app-header">
        <div className="header-top">
          <div className="brand-group">
            <span className="brand-mark">P</span>
            <h1 className="brand-title">PerAc</h1>
            {workspacePath && (
              <span className="workspace-pill" title={workspacePath}>
                {workspacePath}
              </span>
            )}
          </div>

          <div className="header-actions">
            <span
              className={healthBadgeClass}
              role="status"
              aria-live="polite"
              title="Updated automatically by background filesystem watcher"
            >
              <span className="health-dot" />
              {health ? health.summary : "Checking health…"}
            </span>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => void handleSwitchWorkspace()}
            >
              Switch Workspace…
            </button>
            <button
              type="button"
              className="btn btn-sm"
              disabled={refreshing}
              onClick={() => void refreshWorkspaceData()}
            >
              {refreshing ? "Refreshing…" : "Refresh"}
            </button>
          </div>
        </div>

        <nav className="nav-tabs" aria-label="Primary sections">
          <button
            type="button"
            className={`nav-tab ${tab === "overview" ? "active" : ""}`}
            onClick={() => setTab("overview")}
          >
            Overview
          </button>
          <button
            type="button"
            className={`nav-tab ${tab === "catalogue" ? "active" : ""}`}
            onClick={() => setTab("catalogue")}
          >
            Catalogue
            {catalogue && (
              <span className="tab-tag">{catalogue.assets.length}</span>
            )}
          </button>
          <button
            type="button"
            className={`nav-tab ${tab === "routing" ? "active" : ""}`}
            onClick={() => setTab("routing")}
          >
            Routing &amp; Evals
          </button>
          <button
            type="button"
            className={`nav-tab ${tab === "usage" ? "active" : ""}`}
            onClick={() => setTab("usage")}
          >
            Usage &amp; Pruning
          </button>
        </nav>
      </header>

      <main className="main-content">
        {error && (
          <div className="banner banner-error" role="alert">
            <span className="banner-message">{error}</span>
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              onClick={() => setError(null)}
            >
              Dismiss
            </button>
          </div>
        )}

        {tab === "overview" && (
          <OverviewView
            key={`overview:${workspacePath}`}
            overview={overview}
            loading={refreshing}
            budgetLimit={settings?.budgetLimit ?? null}
            onRefresh={() => refreshWorkspaceData()}
            onError={reportError}
          />
        )}

        {tab === "catalogue" && (
          <CatalogueView
            key={`catalogue:${workspacePath}`}
            catalogue={catalogue}
            loading={refreshing}
            onRefresh={() => refreshWorkspaceData()}
            onError={reportError}
          />
        )}

        {tab === "routing" && (
          <RoutingEvalsView
            key={`routing:${workspacePath}`}
            ollamaUrl={settings?.ollamaUrl ?? "http://127.0.0.1:11434"}
            onError={reportError}
          />
        )}

        {tab === "usage" && (
          <UsagePruneView
            key={`usage:${workspacePath}`}
            defaultStaleDays={settings?.staleDays ?? 90}
            onRefresh={() => refreshWorkspaceData()}
            onError={reportError}
          />
        )}
      </main>
    </div>
  );
}

export default App;
