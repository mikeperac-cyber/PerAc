import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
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
  openInEditor,
  repairHarnesses,
  selectWorkspace,
  summarizeSyncActions,
  syncHarnesses,
  syncPlugin,
  type AppSettings,
  type CatalogueDto,
  type HealthSnapshot,
  type OverviewDto,
  type SyncReport,
  type WorkspaceStatus,
} from "./api";
import type { PaletteCommandItem } from "./components/CommandPalette";
import { OverviewView, type AppNavTab } from "./views/Overview";
import {
  createSingleFlightRunner,
  healthScoreTone,
  trustGradeTone,
  type SingleFlightRunner,
} from "./views/viewHelpers";

const CommandPalette = lazy(() =>
  import("./components/CommandPalette").then((m) => ({
    default: m.CommandPalette,
  })),
);
const SettingsModal = lazy(() =>
  import("./components/SettingsModal").then((m) => ({
    default: m.SettingsModal,
  })),
);
const GuidanceEvolutionView = lazy(() =>
  import("./views/GuidanceEvolution").then((m) => ({
    default: m.GuidanceEvolutionView,
  })),
);
const CatalogueView = lazy(() =>
  import("./views/Catalogue").then((m) => ({
    default: m.CatalogueView,
  })),
);
const RoutingEvalsView = lazy(() =>
  import("./views/RoutingEvals").then((m) => ({
    default: m.RoutingEvalsView,
  })),
);
const UsagePruneView = lazy(() =>
  import("./views/UsagePrune").then((m) => ({
    default: m.UsagePruneView,
  })),
);

interface RefreshWorkspaceOptions {
  budgetLimitOverride?: number | null;
  includeSettings?: boolean;
}

export function App() {
  const [tab, setTab] = useState<AppNavTab>("overview");
  const [workspaceStatus, setWorkspaceStatus] =
    useState<WorkspaceStatus | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [overview, setOverview] = useState<OverviewDto | null>(null);
  const [catalogue, setCatalogue] = useState<CatalogueDto | null>(null);
  const [health, setHealth] = useState<HealthSnapshot | null>(null);

  const [booting, setBooting] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [actionNotice, setActionNotice] = useState<string | null>(null);

  const [onboardingPath, setOnboardingPath] = useState("");
  const [useStarter, setUseStarter] = useState(true);
  const [initializing, setInitializing] = useState(false);

  const [paletteOpen, setPaletteOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [openReportRequested, setOpenReportRequested] = useState(false);
  const [openSecurityRequested, setOpenSecurityRequested] = useState(false);
  const [openImportRequested, setOpenImportRequested] = useState(false);
  const [focusHooksRequested, setFocusHooksRequested] = useState(false);
  const [externalPluginSync, setExternalPluginSync] = useState<{
    plugin: string;
    report: SyncReport;
  } | null>(null);

  const mountedRef = useRef(true);
  const workspaceStatusRef = useRef<WorkspaceStatus | null>(null);
  const settingsRef = useRef<AppSettings | null>(null);
  const workspaceEpochRef = useRef(0);
  const refreshRunnerRef = useRef<SingleFlightRunner<RefreshWorkspaceOptions> | null>(
    null,
  );

  const shortcutHint = useMemo(() => {
    const isMac =
      typeof navigator !== "undefined" &&
      /Mac|iPhone|iPad/i.test(navigator.platform || navigator.userAgent);
    return isMac ? "⌘K" : "Ctrl+K";
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    settingsRef.current = settings;
  }, [settings]);

  const reportError = useCallback((err: unknown) => {
    setError(formatErrorMessage(err));
  }, []);

  const refreshWorkspaceData = useCallback(
    (options?: RefreshWorkspaceOptions) => {
      if (!refreshRunnerRef.current) {
        refreshRunnerRef.current = createSingleFlightRunner<RefreshWorkspaceOptions>(
          async (opts) => {
            const epoch = workspaceEpochRef.current;
            setRefreshing(true);
            try {
              const shouldFetchSettings =
                Boolean(opts?.includeSettings) || settingsRef.current === null;
              const [nextSettings, nextOverview, nextCatalogue] =
                await Promise.all([
                  shouldFetchSettings
                    ? getSettings()
                    : Promise.resolve(settingsRef.current),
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
              if (shouldFetchSettings && nextSettings) {
                settingsRef.current = nextSettings;
                setSettings(nextSettings);
              }
              const effectiveSettings = nextSettings ?? settingsRef.current;
              setOverview(nextOverview);
              setCatalogue(nextCatalogue);
              const limit =
                opts?.budgetLimitOverride !== undefined
                  ? opts.budgetLimitOverride
                  : effectiveSettings?.budgetLimit ?? null;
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
      return refreshRunnerRef.current.trigger(options);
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
        settingsRef.current = loadedSettings;
        setWorkspaceStatus(status);
        setSettings(loadedSettings);
        if (isUninitialized(status)) {
          setOnboardingPath(status.suggestedPath);
        } else {
          await refreshWorkspaceData({
            budgetLimitOverride: loadedSettings.budgetLimit,
          });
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

  useEffect(() => {
    const handleGlobalKey = (e: KeyboardEvent) => {
      if (
        (e.metaKey || e.ctrlKey) &&
        !e.altKey &&
        e.key.toLowerCase() === "k"
      ) {
        if (workspaceStatusRef.current?.kind === "ready") {
          e.preventDefault();
          setSettingsOpen(false);
          setPaletteOpen((prev) => !prev);
        }
      }
    };
    window.addEventListener("keydown", handleGlobalKey);
    return () => window.removeEventListener("keydown", handleGlobalKey);
  }, []);

  const applyWorkspaceStatus = useCallback(
    async (nextStatus: WorkspaceStatus) => {
      workspaceEpochRef.current += 1;
      workspaceStatusRef.current = nextStatus;
      setWorkspaceStatus(nextStatus);
      setExternalPluginSync(null);
      setOpenReportRequested(false);
      setOpenSecurityRequested(false);
      setOpenImportRequested(false);
      setFocusHooksRequested(false);
      if (isUninitialized(nextStatus)) {
        setOnboardingPath(nextStatus.suggestedPath);
        setOverview(null);
        setCatalogue(null);
        setHealth(null);
        setPaletteOpen(false);
      } else {
        await refreshWorkspaceData({ includeSettings: true });
      }
    },
    [refreshWorkspaceData],
  );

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

  const handleSettingsSaved = useCallback(
    async (saved: AppSettings, workspaceChanged: boolean) => {
      settingsRef.current = saved;
      setSettings(saved);
      setActionNotice("Settings saved.");
      if (workspaceChanged) {
        const nextStatus = await getWorkspaceStatus();
        await applyWorkspaceStatus(nextStatus);
      } else {
        await refreshWorkspaceData({ budgetLimitOverride: saved.budgetLimit });
      }
    },
    [applyWorkspaceStatus, refreshWorkspaceData],
  );

  const consumeOpenReport = useCallback(() => {
    setOpenReportRequested(false);
  }, []);

  const consumeOpenSecurity = useCallback(() => {
    setOpenSecurityRequested(false);
  }, []);

  const consumeOpenImport = useCallback(() => {
    setOpenImportRequested(false);
  }, []);

  const consumeFocusHooks = useCallback(() => {
    setFocusHooksRequested(false);
  }, []);

  const handleOpenSecurityAuditFromOverview = useCallback(() => {
    setTab("catalogue");
    setOpenSecurityRequested(true);
  }, []);

  const commandItems = useMemo<PaletteCommandItem[]>(() => {
    const views: PaletteCommandItem[] = [
      {
        id: "view:overview",
        category: "view",
        title: "Overview",
        subtitle: "Health score cockpit, harness links, and context budgets",
        keywords: "dashboard checks doctor budget",
        onSelect: () => setTab("overview"),
      },
      {
        id: "view:guidance",
        category: "view",
        title: "Guidance & Evolution",
        subtitle: "Task advisor, self-evolution studio, rollback, gap miner",
        keywords: "evolve guide advisor workflow gaps",
        onSelect: () => setTab("guidance"),
      },
      {
        id: "view:catalogue",
        category: "view",
        title: "Catalogue",
        subtitle: "Assets, profiles, plugin bundles, and new asset scaffolding",
        keywords: "skills agents mcp plugins profiles",
        onSelect: () => setTab("catalogue"),
      },
      {
        id: "view:routing",
        category: "view",
        title: "Routing & Evals",
        subtitle: "Lexical/LLM prompt routing and judge benchmarks",
        keywords: "route evals ollama openai-compat",
        onSelect: () => setTab("routing"),
      },
      {
        id: "view:usage",
        category: "view",
        title: "Usage & Pruning",
        subtitle: "Transcript utilization scan and deprecation scorecard",
        keywords: "usage prune transcripts stale",
        onSelect: () => setTab("usage"),
      },
    ];

    const actions: PaletteCommandItem[] = [
      {
        id: "action:sync-all",
        category: "action",
        title: "Sync All Harnesses",
        subtitle:
          "Apply workspace asset links across all 8 harnesses (Claude, Codex, Cursor, Gemini, OpenCode, Windsurf, Cline, Copilot)",
        keywords:
          "sync apply harnesses claude codex cursor gemini opencode windsurf cline copilot",
        onSelect: () => {
          void (async () => {
            try {
              const report = await syncHarnesses({ apply: true });
              const summary = summarizeSyncActions(report);
              setActionNotice(
                `Synced all harnesses: ${summary.applied} applied, ${summary.skipped} skipped.`,
              );
              await refreshWorkspaceData();
            } catch (err) {
              reportError(err);
            }
          })();
        },
      },
      {
        id: "action:repair-harnesses",
        category: "action",
        title: "Repair Harnesses",
        subtitle: "Run doctor --fix --apply to repair broken or drifted links",
        keywords: "doctor fix repair links",
        onSelect: () => {
          void (async () => {
            try {
              const report = await repairHarnesses({ apply: true });
              setActionNotice(
                `Doctor repair finished (${report.repairs.length} item(s)).`,
              );
              await refreshWorkspaceData();
            } catch (err) {
              reportError(err);
            }
          })();
        },
      },
      {
        id: "action:security-audit",
        category: "action",
        title: "Security Audit",
        subtitle: "Run static security scan & inspect Trust Score in Catalogue",
        keywords: "security audit trust firewall scan findings",
        onSelect: () => {
          setTab("catalogue");
          setOpenSecurityRequested(true);
        },
      },
      {
        id: "action:quarantined-import",
        category: "action",
        title: "Quarantined Import",
        subtitle:
          "Stage, audit, and install external skills, .perac-pack.json bundles, or Git repos",
        keywords: "import quarantine pack github external skill",
        onSelect: () => {
          setTab("catalogue");
          setOpenImportRequested(true);
        },
      },
      {
        id: "action:export-report",
        category: "action",
        title: "Export Health Report",
        subtitle:
          "Generate shareable SVG badge, Markdown summary, or JSON workspace report",
        keywords: "report badge svg markdown export share",
        onSelect: () => {
          setTab("overview");
          setOpenReportRequested(true);
        },
      },
      {
        id: "action:install-hooks",
        category: "action",
        title: "Install Guardrail Hooks",
        subtitle:
          "Preview or install deterministic runtime hooks for Claude Code & Gemini CLI",
        keywords: "hooks guardrails telemetry claude gemini pre-tool",
        onSelect: () => {
          setTab("usage");
          setFocusHooksRequested(true);
        },
      },
      {
        id: "action:evolution-lab",
        category: "action",
        title: "Open Evolution Lab",
        subtitle: "Jump to Guidance & Evolution studio",
        keywords: "evolve propose tune",
        onSelect: () => setTab("guidance"),
      },
      {
        id: "action:settings",
        category: "action",
        title: "Settings",
        subtitle: "Configure workspace path, provider, URLs, budget, and stale days",
        keywords: "preferences config provider ollama openai",
        onSelect: () => setSettingsOpen(true),
      },
    ];

    const plugins: PaletteCommandItem[] = (catalogue?.plugins ?? []).map(
      (plugin) => ({
        id: `plugin:${plugin.name}`,
        category: "plugin",
        title: plugin.name,
        subtitle: `${plugin.path} — Preview bundle sync`,
        keywords: `${plugin.description} ${plugin.harnesses.join(" ")}`,
        badge: `v${plugin.version || "0"}`,
        onSelect: () => {
          void (async () => {
            try {
              const report = await syncPlugin({
                plugin: plugin.name,
                apply: false,
              });
              setExternalPluginSync({ plugin: plugin.name, report });
              setTab("catalogue");
            } catch (err) {
              reportError(err);
            }
          })();
        },
      }),
    );

    const assets: PaletteCommandItem[] = (catalogue?.assets ?? []).map(
      (asset) => ({
        id: `asset:${asset.path}`,
        category: "asset",
        title: asset.name,
        subtitle: asset.path,
        keywords: `${asset.description} ${asset.status} ${asset.harnesses.join(" ")}`,
        badge: asset.assetType,
        onSelect: () => {
          void openInEditor(asset.path).catch(reportError);
        },
      }),
    );

    return [...views, ...actions, ...plugins, ...assets];
  }, [catalogue, refreshWorkspaceData, reportError]);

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
                location. Follow the 3-step setup to bootstrap your local-first
                control plane.
              </p>
            </div>
          </div>

          <ol className="onboarding-steps" aria-label="Guided workspace setup steps">
            <li className="onboarding-step onboarding-step-active">
              <span className="onboarding-step-num">1</span>
              <div>
                <strong>Initialize Starter Workspace</strong>
                <div className="section-subtitle">
                  Create a git-ready workspace with starter skills, agents,
                  profiles, evals, and guardrail policy (or open an existing
                  folder).
                </div>
              </div>
            </li>
            <li className="onboarding-step">
              <span className="onboarding-step-num">2</span>
              <div>
                <strong>Audit &amp; Check Health</strong>
                <div className="section-subtitle">
                  Automatically compute your 6-pillar Health Score and static
                  security Trust Score (<code className="mono">0–100</code>).
                </div>
              </div>
            </li>
            <li className="onboarding-step">
              <span className="onboarding-step-num">3</span>
              <div>
                <strong>Sync Harnesses or Enable Lazy Mode</strong>
                <div className="section-subtitle">
                  Link across up to 8 harnesses in Full Mode or load{" "}
                  <code className="mono">perac-router</code> on demand for ~90%
                  standing token savings.
                </div>
              </div>
            </li>
          </ol>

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
                Include starter skills, agents, profiles, evals &amp; guardrails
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

  const guideScore = overview?.guide.health_score;
  const guideTone =
    guideScore !== undefined ? healthScoreTone(guideScore) : "ok";
  const trustGrade = overview?.audit.grade;
  const trustTone = trustGrade ? trustGradeTone(trustGrade) : "ok";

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
            {overview && (
              <>
                <button
                  type="button"
                  className={`badge badge-${guideTone === "err" ? "err" : guideTone === "warn" ? "warn" : "ok"} badge-btn`}
                  title="Workspace Health Score — click to open Guidance & Evolution"
                  onClick={() => setTab("guidance")}
                >
                  Score {overview.guide.health_score} ({overview.guide.grade})
                </button>
                <button
                  type="button"
                  className={`badge badge-${trustTone} badge-btn`}
                  title="Security Trust Score — click to open Security Audit in Catalogue"
                  onClick={() => {
                    setTab("catalogue");
                    setOpenSecurityRequested(true);
                  }}
                >
                  Trust {overview.audit.trust_score} ({overview.audit.grade})
                </button>
              </>
            )}
            <button
              type="button"
              className="btn btn-sm palette-trigger-btn"
              onClick={() => setPaletteOpen(true)}
              aria-label={`Open command palette (${shortcutHint})`}
            >
              <span>Command…</span>
              <kbd className="kbd-hint">{shortcutHint}</kbd>
            </button>
            <button
              type="button"
              className="btn btn-sm"
              aria-label="Open settings"
              title="Settings"
              disabled={!settings}
              onClick={() => setSettingsOpen(true)}
            >
              ⚙ Settings
            </button>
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
              onClick={() =>
                void refreshWorkspaceData({ includeSettings: true })
              }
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
            className={`nav-tab ${tab === "guidance" ? "active" : ""}`}
            onClick={() => setTab("guidance")}
          >
            Guidance &amp; Evolution
            {overview && overview.guide.actions.length > 0 && (
              <span className="tab-tag">{overview.guide.actions.length}</span>
            )}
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

        {actionNotice && (
          <div className="banner banner-success" role="status">
            <span className="banner-message">{actionNotice}</span>
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              onClick={() => setActionNotice(null)}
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
            openReportRequested={openReportRequested}
            onConsumeOpenReport={consumeOpenReport}
            onOpenSecurityAudit={handleOpenSecurityAuditFromOverview}
            onRefresh={() => refreshWorkspaceData()}
            onNavigate={setTab}
            onError={reportError}
          />
        )}

        <Suspense fallback={<div className="panel muted">Loading view…</div>}>
          {tab === "guidance" && (
            <GuidanceEvolutionView
              key={`guidance:${workspacePath}`}
              defaultProvider={settings?.provider ?? "ollama"}
              ollamaUrl={settings?.ollamaUrl ?? "http://127.0.0.1:11434"}
              apiUrl={settings?.apiUrl ?? null}
              onRefresh={() => refreshWorkspaceData()}
              onError={reportError}
            />
          )}

          {tab === "catalogue" && (
            <CatalogueView
              key={`catalogue:${workspacePath}`}
              catalogue={catalogue}
              loading={refreshing}
              initialAudit={overview?.audit ?? null}
              openSecurityRequested={openSecurityRequested}
              onConsumeOpenSecurity={consumeOpenSecurity}
              openImportRequested={openImportRequested}
              onConsumeOpenImport={consumeOpenImport}
              externalPluginSync={externalPluginSync}
              onClearExternalPluginSync={() => setExternalPluginSync(null)}
              onRefresh={() => refreshWorkspaceData()}
              onError={reportError}
            />
          )}

          {tab === "routing" && (
            <RoutingEvalsView
              key={`routing:${workspacePath}`}
              defaultProvider={settings?.provider ?? "ollama"}
              ollamaUrl={settings?.ollamaUrl ?? "http://127.0.0.1:11434"}
              apiUrl={settings?.apiUrl ?? null}
              onOpenEvolutionLab={() => setTab("guidance")}
              onError={reportError}
            />
          )}

          {tab === "usage" && (
            <UsagePruneView
              key={`usage:${workspacePath}`}
              defaultStaleDays={settings?.staleDays ?? 90}
              focusHooksRequested={focusHooksRequested}
              onConsumeFocusHooks={consumeFocusHooks}
              onRefresh={() => refreshWorkspaceData()}
              onError={reportError}
            />
          )}
        </Suspense>
      </main>

      {paletteOpen && (
        <Suspense fallback={null}>
          <CommandPalette
            open={paletteOpen}
            items={commandItems}
            onClose={() => setPaletteOpen(false)}
          />
        </Suspense>
      )}

      {settings && settingsOpen && (
        <Suspense fallback={null}>
          <SettingsModal
            open={settingsOpen}
            settings={settings}
            onClose={() => setSettingsOpen(false)}
            onSaved={handleSettingsSaved}
            onError={reportError}
          />
        </Suspense>
      )}
    </div>
  );
}

export default App;
