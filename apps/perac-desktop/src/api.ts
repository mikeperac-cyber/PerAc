import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export const HEALTH_UPDATED_EVENT = "perac://health-updated";

export type HarnessKind =
  | "claude"
  | "codex"
  | "cursor"
  | "gemini"
  | "opencode"
  | "windsurf"
  | "cline"
  | "copilot";
export type AssetType = "skill" | "agent" | "mcp" | "plugin";
export type AssetStatus = "active" | "trial" | "deprecated";
export type Severity = "problem" | "warning" | "note";
export type AuditSeverity = "critical" | "high" | "medium" | "low";
export type SyncMode = "full" | "lazy";
export type ReportFormat = "markdown" | "svg" | "json";
export type EvalVerdict = "keep" | "narrow" | "remove";
export type PruneVerdict = "keep" | "narrow" | "deprecate";
export type HealthLevel = "ok" | "drift" | "error";
export type ProviderKind = "ollama" | "openai-compat";
export type ActionPriority = "critical" | "high" | "medium" | "low";
export type GuidedActionKind =
  | "fix-check"
  | "fix-security"
  | "repair-harnesses"
  | "sync-harnesses"
  | "resolve-collision"
  | "tune-description"
  | "generate-eval-task"
  | "run-eval"
  | "run-route"
  | "deprecate-unused"
  | "inspect-plugin";
export type ProposalKind =
  | "rewrite-description"
  | "create-eval-task"
  | "add-route-cases";

export const HARNESS_ORDER: readonly HarnessKind[] = [
  "claude",
  "codex",
  "cursor",
  "gemini",
  "opencode",
  "windsurf",
  "cline",
  "copilot",
];

export interface HealthSnapshot {
  level: HealthLevel;
  problems: number;
  driftedOrDangling: number;
  overBudget: boolean;
  summary: string;
}

export type WorkspaceStatus =
  | { kind: "ready"; path: string }
  | { kind: "uninitialized"; suggestedPath: string };

export interface AppSettings {
  workspacePath: string;
  ollamaUrl: string;
  provider: ProviderKind;
  apiUrl: string | null;
  budgetLimit: number | null;
  staleDays: number;
}

export interface Finding {
  rule: string;
  severity: Severity;
  message: string;
}

export interface CheckReport {
  ok: boolean;
  assets: number;
  problems: string[];
  warnings: string[];
  notes: string[];
  details: Finding[];
}

export interface HarnessHealth {
  target: HarnessKind;
  present: boolean;
  sync_mode: SyncMode;
  linked: number;
  missing: number;
  dangling: number;
  foreign: number;
  copy: number;
  drifted: number;
  orphan: number;
  expected: number;
}

export interface RepairItem {
  harness: HarnessKind;
  asset: string;
  action: string;
  applied: boolean;
  backup: string | null;
}

export interface DoctorReport {
  ok: boolean;
  per_harness: HarnessHealth[];
  repairs: RepairItem[];
  hook_enabled: boolean;
  warnings: string[];
  errors: string[];
}

export interface SyncAction {
  harness: HarnessKind;
  asset: string;
  action: string;
  applied: boolean;
  backup: string | null;
}

export interface SyncReport {
  apply: boolean;
  actions: SyncAction[];
  skipped: string[];
  warnings: string[];
}

export interface ProfileBudget {
  profile: string;
  assets: number;
  tokens: number;
}

export interface Collision {
  a: string;
  b: string;
  similarity: number;
}

export interface PillarScore {
  pillar: string;
  score: number;
  max_score: number;
  summary: string;
}

export interface GuidedAction {
  id: string;
  priority: ActionPriority;
  pillar: string;
  kind: GuidedActionKind;
  title: string;
  reason: string;
  target_asset: string | null;
  cli_command: string;
  auto_fixable: boolean;
}

export interface GuideReport {
  health_score: number;
  grade: string;
  trust_score: number;
  audit_findings: number;
  pillars: PillarScore[];
  actions: GuidedAction[];
  routing_accuracy: number | null;
  active_assets: number;
  total_tokens: number;
}

export interface AuditFinding {
  rule_id: string;
  severity: AuditSeverity;
  path: string;
  line: number | null;
  message: string;
  excerpt: string | null;
  remediation: string;
  waived: boolean;
}

export interface AuditReport {
  trust_score: number;
  grade: string;
  files_scanned: number;
  findings: AuditFinding[];
  waived_count: number;
}

export interface ImportedAssetPreview {
  asset_type: AssetType;
  name: string;
  target_path: string;
  normalized_notes: string[];
  token_delta: number;
}

export interface ImportReport {
  source: string;
  applied: boolean;
  blocked_by_security: boolean;
  assets: ImportedAssetPreview[];
  audit: AuditReport;
  new_collisions: Collision[];
  route_accuracy_before: number | null;
  route_accuracy_after: number | null;
  warnings: string[];
}

export interface PackFile {
  rel_path: string;
  sha256: string;
  content_utf8: string;
}

export interface PackAsset {
  asset_type: AssetType;
  name: string;
  path: string;
  sha256: string;
  files: PackFile[];
}

export interface PeracPack {
  version: number;
  name: string;
  created_at: string;
  description: string;
  trust_score: number;
  assets: PackAsset[];
  profiles: string[];
  plugins: string[];
}

export interface StackDetection {
  detected_stacks: string[];
  recommended_profile: string | null;
  recommended_plugins: string[];
  recommended_skills: string[];
}

export interface ProjectSyncReport {
  project_dir: string;
  sync_mode: SyncMode;
  full_tokens: number;
  carried_tokens: number;
  budget_ok: boolean;
  sync: SyncReport;
}

export interface HookInstallStatus {
  harness: HarnessKind;
  supported: boolean;
  installed: boolean;
  action: string;
  applied: boolean;
  backup: string | null;
  note: string | null;
}

export interface TelemetryEvent {
  ts: string;
  harness: string;
  event: string;
  tool: string | null;
  asset: string | null;
  decision: string | null;
  rule_id: string | null;
}

export interface HistorySnapshot {
  ts: string;
  health_score: number;
  grade: string;
  trust_score: number;
  routing_accuracy: number | null;
  active_assets: number;
  total_tokens: number;
  collisions: number;
  blocked_guardrails: number;
}

export interface AssetRecommendation {
  path: string;
  asset_type: AssetType;
  name: string;
  description: string;
  confidence: number;
  matched_terms: string[];
}

export interface WorkflowStep {
  step: number;
  phase: string;
  asset_path: string;
  reason: string;
}

export interface TaskGuidance {
  task: string;
  recommendations: AssetRecommendation[];
  recommended_plugins: string[];
  ambiguity_warning: string | null;
  workflow: WorkflowStep[];
}

export interface ProposalMetrics {
  before_accuracy: number | null;
  after_accuracy: number | null;
  before_collisions: number;
  after_collisions: number;
}

export interface EvolutionProposal {
  id: string;
  kind: ProposalKind;
  asset_path: string;
  target_file: string;
  title: string;
  rationale: string;
  before_text: string | null;
  after_text: string;
  metrics: ProposalMetrics;
  verified_improvement: boolean;
}

export interface EvolutionPlan {
  provider: string;
  baseline_accuracy: number | null;
  baseline_collisions: number;
  proposals: EvolutionProposal[];
}

export interface FileSnapshot {
  rel_path: string;
  existed: boolean;
  previous_content: string | null;
}

export interface EvolutionRecord {
  id: string;
  timestamp: string;
  summary: string;
  proposal_ids: string[];
  files_touched: string[];
  rolled_back: boolean;
  snapshots: FileSnapshot[];
}

export interface EvolutionApplyReport {
  apply: boolean;
  record_id: string | null;
  applied_proposals: string[];
  touched_files: string[];
}

export interface RollbackReport {
  apply: boolean;
  record_id: string;
  restored_files: string[];
  deleted_files: string[];
}

export interface SkillGap {
  cluster: string;
  occurrences: number;
  sample_prompts: string[];
  nearest_asset: string | null;
  nearest_score: number;
  suggested_name: string;
  suggested_description: string;
}

export interface GapReport {
  scanned_files: number;
  extracted_prompts: number;
  gaps: SkillGap[];
}

export interface PluginBundle {
  name: string;
  version: string;
  description: string;
  path: string;
  harnesses: string[];
  skills: string[];
  agents: string[];
  mcp: string[];
  status: AssetStatus;
  valid: boolean;
  missing_entries: string[];
}

export interface ScaffoldResult {
  path: string;
  entry_file: string;
  eval_task: string | null;
  route_file: string | null;
  index_updated: boolean;
}

export interface AssetBudgetPreviewDto {
  tokens: number;
  collisions: Collision[];
}

export interface OverviewDto {
  workspacePath: string;
  checks: CheckReport;
  doctor: DoctorReport;
  totalTokens: number;
  lazyTokens: number;
  activeAssets: number;
  profileBudgets: ProfileBudget[];
  collisions: Collision[];
  audit: AuditReport;
  guide: GuideReport;
  history: HistorySnapshot[];
}

export interface CatalogueAssetDto {
  path: string;
  assetType: AssetType;
  name: string;
  description: string;
  status: AssetStatus;
  harnesses: string[];
  tokens: number;
}

export interface CatalogueProfileDto {
  name: string;
  description: string | null;
  skills: string[];
  agents: string[];
  mcp: string[];
}

export interface CatalogueDto {
  assets: CatalogueAssetDto[];
  profiles: CatalogueProfileDto[];
  collisions: Collision[];
  plugins: PluginBundle[];
}

export interface EvalTask {
  name: string;
  file: string;
  asset: string;
  repeats: number;
  prompt: string;
  criteria: string;
}

export interface EvalResultSummary {
  file: string;
  task: string;
  asset: string;
  recorded: string;
  model: string;
  harness: string;
  judge: string | null;
  verdict: EvalVerdict | null;
  human_override: boolean;
}

export interface RouteCase {
  file: string;
  prompt: string;
  expected: string;
}

export interface EvalSuiteDto {
  tasks: EvalTask[];
  taskProblems: string[];
  results: EvalResultSummary[];
  routeCases: RouteCase[];
  routeProblems: string[];
}

export interface RouteCaseResult {
  prompt: string;
  expected: string;
  chosen: string | null;
  ok: boolean;
}

export interface ConfusionPair {
  pair: string;
  count: number;
}

export interface RouteReport {
  router: string;
  total: number;
  right: number;
  accuracy: number;
  results: RouteCaseResult[];
  confusions: ConfusionPair[];
}

export interface CriterionGrade {
  criterion: string;
  baseline: string;
  with_asset: string;
  note: string;
}

export interface JudgeVerdict {
  criteria: CriterionGrade[];
  verdict: EvalVerdict;
  summary: string;
}

export interface EvalRunResult {
  task: string;
  asset: string;
  model: string;
  judge_model: string;
  baseline_output: string;
  with_asset_output: string;
  judge: JudgeVerdict;
  result_file: string;
}

export interface UsageRow {
  asset_type: AssetType;
  name: string;
  count: number;
  first_ms: number;
  last_ms: number;
}

export interface UsageScan {
  files: number;
  lines: number;
  rows: UsageRow[];
  unsupported_sources: string[];
  guardrail_events: number;
}

export interface PruneCard {
  path: string;
  asset_type: AssetType;
  name: string;
  status: AssetStatus;
  hits: number;
  last: string | null;
  has_eval_result: boolean;
  verdict: PruneVerdict;
  reason: string;
}

export interface UsagePruneDto {
  scan: UsageScan;
  cards: PruneCard[];
}

export interface CatalogueFilter {
  query?: string;
  assetType?: AssetType | "all";
  status?: AssetStatus | "all";
}

export interface SyncSummary {
  mode: "dry-run" | "applied";
  total: number;
  planned: number;
  applied: number;
  skipped: number;
  actionable: SyncAction[];
}

export function getWorkspaceStatus(): Promise<WorkspaceStatus> {
  return invoke<WorkspaceStatus>("get_workspace_status");
}

export function initWorkspace(
  path: string,
  useStarter: boolean,
): Promise<WorkspaceStatus> {
  return invoke<WorkspaceStatus>("init_workspace", { path, useStarter });
}

export function selectWorkspace(path: string): Promise<WorkspaceStatus> {
  return invoke<WorkspaceStatus>("select_workspace", { path });
}

export function getSettings(): Promise<AppSettings> {
  return invoke<AppSettings>("get_settings");
}

export function saveSettings(settings: AppSettings): Promise<AppSettings> {
  return invoke<AppSettings>("save_settings", { settings });
}

export function getOverview(): Promise<OverviewDto> {
  return invoke<OverviewDto>("get_overview");
}

export function listCatalogue(): Promise<CatalogueDto> {
  return invoke<CatalogueDto>("list_catalogue");
}

export function setAssetStatus(
  assetPath: string,
  status: AssetStatus,
): Promise<boolean> {
  return invoke<boolean>("set_asset_status", { assetPath, status });
}

export function setProfileMembership(
  profile: string,
  assetType: AssetType,
  name: string,
  included: boolean,
): Promise<void> {
  return invoke<void>("set_profile_membership", {
    profile,
    assetType,
    name,
    included,
  });
}

export function importSkill(
  sourceDir: string,
  name?: string | null,
): Promise<string> {
  return invoke<string>("import_skill", {
    sourceDir,
    name: name ?? null,
  });
}

export function openInEditor(relPath: string): Promise<void> {
  return invoke<void>("open_in_editor", { relPath });
}

export function syncHarnesses(options?: {
  target?: HarnessKind | null;
  profile?: string | null;
  apply?: boolean;
  mode?: SyncMode | null;
}): Promise<SyncReport> {
  return invoke<SyncReport>("sync_harnesses", {
    target: options?.target ?? null,
    profile: options?.profile ?? null,
    apply: options?.apply ?? false,
    mode: options?.mode ?? null,
  });
}

export function repairHarnesses(options?: {
  target?: HarnessKind | null;
  apply?: boolean;
}): Promise<DoctorReport> {
  return invoke<DoctorReport>("repair_harnesses", {
    target: options?.target ?? null,
    apply: options?.apply ?? false,
  });
}

export function listOllamaModels(): Promise<string[]> {
  return invoke<string[]>("list_ollama_models");
}

export function listEvalSuite(): Promise<EvalSuiteDto> {
  return invoke<EvalSuiteDto>("list_eval_suite");
}

export function runRoute(options?: {
  model?: string | null;
  timeoutSecs?: number;
  provider?: ProviderKind | null;
  apiUrl?: string | null;
}): Promise<RouteReport> {
  return invoke<RouteReport>("run_route", {
    model: options?.model ?? null,
    timeoutSecs: options?.timeoutSecs ?? 30,
    provider: options?.provider ?? null,
    apiUrl: options?.apiUrl ?? null,
  });
}

export function runEval(params: {
  taskName: string;
  model: string;
  judge?: string | null;
  timeoutSecs?: number;
  provider?: ProviderKind | null;
  apiUrl?: string | null;
}): Promise<EvalRunResult> {
  return invoke<EvalRunResult>("run_eval", {
    taskName: params.taskName,
    model: params.model,
    judge: params.judge ?? null,
    timeoutSecs: params.timeoutSecs ?? 60,
    provider: params.provider ?? null,
    apiUrl: params.apiUrl ?? null,
  });
}

export function overrideEvalVerdict(params: {
  resultFile: string;
  verdict: EvalVerdict;
  note?: string | null;
}): Promise<string> {
  return invoke<string>("override_eval_verdict", {
    resultFile: params.resultFile,
    verdict: params.verdict,
    note: params.note ?? null,
  });
}

export function getUsageAndPrune(options?: {
  days?: number;
  staleDays?: number;
}): Promise<UsagePruneDto> {
  return invoke<UsagePruneDto>("get_usage_and_prune", {
    days: options?.days ?? 30,
    staleDays: options?.staleDays ?? 90,
  });
}

export function applyPrune(options?: {
  days?: number;
  staleDays?: number;
}): Promise<string[]> {
  return invoke<string[]>("apply_prune", {
    days: options?.days ?? 30,
    staleDays: options?.staleDays ?? 90,
  });
}

export function getGuide(includeUsage?: boolean): Promise<GuideReport> {
  return invoke<GuideReport>("get_guide", {
    includeUsage: includeUsage ?? false,
  });
}

export function recommendForTask(
  task: string,
  limit?: number,
): Promise<TaskGuidance> {
  return invoke<TaskGuidance>("recommend_for_task", {
    task,
    limit: limit ?? null,
  });
}

export function proposeEvolution(params?: {
  model?: string | null;
  provider?: ProviderKind | null;
  apiUrl?: string | null;
  timeoutSecs?: number;
  maxProposals?: number;
}): Promise<EvolutionPlan> {
  return invoke<EvolutionPlan>("propose_evolution", {
    model: params?.model ?? null,
    provider: params?.provider ?? null,
    apiUrl: params?.apiUrl ?? null,
    timeoutSecs: params?.timeoutSecs ?? null,
    maxProposals: params?.maxProposals ?? null,
  });
}

export function applyEvolution(
  proposals: EvolutionProposal[],
  apply: boolean,
): Promise<EvolutionApplyReport> {
  return invoke<EvolutionApplyReport>("apply_evolution", {
    proposals,
    apply,
  });
}

export function listEvolutionHistory(): Promise<EvolutionRecord[]> {
  return invoke<EvolutionRecord[]>("list_evolution_history");
}

export function rollbackEvolution(
  id: string,
  apply: boolean,
): Promise<RollbackReport> {
  return invoke<RollbackReport>("rollback_evolution", { id, apply });
}

export function minePromptGaps(params?: {
  days?: number;
  minCount?: number;
  maxGaps?: number;
}): Promise<GapReport> {
  return invoke<GapReport>("mine_prompt_gaps", {
    days: params?.days ?? null,
    minCount: params?.minCount ?? null,
    maxGaps: params?.maxGaps ?? null,
  });
}

export function syncPlugin(params: {
  plugin: string;
  target?: HarnessKind | null;
  apply: boolean;
}): Promise<SyncReport> {
  return invoke<SyncReport>("sync_plugin", {
    plugin: params.plugin,
    target: params.target ?? null,
    apply: params.apply,
  });
}

export function createAsset(params: {
  assetType: AssetType;
  name: string;
  description: string;
  harnesses: string[];
  withEval: boolean;
}): Promise<ScaffoldResult> {
  return invoke<ScaffoldResult>("create_asset", {
    assetType: params.assetType,
    name: params.name,
    description: params.description,
    harnesses: params.harnesses,
    withEval: params.withEval,
  });
}

export function previewAssetBudget(
  name: string,
  description: string,
): Promise<AssetBudgetPreviewDto> {
  return invoke<AssetBudgetPreviewDto>("preview_asset_budget", {
    name,
    description,
  });
}

export function listProviderModels(params?: {
  provider?: ProviderKind | null;
  apiUrl?: string | null;
}): Promise<string[]> {
  return invoke<string[]>("list_provider_models", {
    provider: params?.provider ?? null,
    apiUrl: params?.apiUrl ?? null,
  });
}

export function runAudit(): Promise<AuditReport> {
  return invoke<AuditReport>("run_audit");
}

export function previewImport(params: {
  source: string;
  nameOverride?: string | null;
  subpath?: string | null;
  gitRef?: string | null;
}): Promise<ImportReport> {
  return invoke<ImportReport>("preview_import", {
    source: params.source,
    nameOverride: params.nameOverride ?? null,
    subpath: params.subpath ?? null,
    gitRef: params.gitRef ?? null,
  });
}

export function applyImport(params: {
  source: string;
  nameOverride?: string | null;
  subpath?: string | null;
  gitRef?: string | null;
  allowRisky?: boolean;
}): Promise<ImportReport> {
  return invoke<ImportReport>("apply_import", {
    source: params.source,
    nameOverride: params.nameOverride ?? null,
    subpath: params.subpath ?? null,
    gitRef: params.gitRef ?? null,
    allowRisky: params.allowRisky ?? false,
  });
}

export function exportPack(params: {
  outPath: string;
  profile?: string | null;
  plugin?: string | null;
  name?: string | null;
  allowRisky?: boolean;
}): Promise<PeracPack> {
  return invoke<PeracPack>("export_pack", {
    outPath: params.outPath,
    profile: params.profile ?? null,
    plugin: params.plugin ?? null,
    name: params.name ?? null,
    allowRisky: params.allowRisky ?? false,
  });
}

export function detectProject(projectDir: string): Promise<StackDetection> {
  return invoke<StackDetection>("detect_project", { projectDir });
}

export function syncProject(params: {
  projectDir: string;
  apply?: boolean;
  force?: boolean;
}): Promise<ProjectSyncReport> {
  return invoke<ProjectSyncReport>("sync_project", {
    projectDir: params.projectDir,
    apply: params.apply ?? false,
    force: params.force ?? false,
  });
}

export function getHooksStatus(
  targets?: HarnessKind[] | null,
): Promise<HookInstallStatus[]> {
  return invoke<HookInstallStatus[]>("get_hooks_status", {
    targets: targets ?? null,
  });
}

export function installHooks(options?: {
  targets?: HarnessKind[] | null;
  apply?: boolean;
}): Promise<HookInstallStatus[]> {
  return invoke<HookInstallStatus[]>("install_hooks", {
    targets: options?.targets ?? null,
    apply: options?.apply ?? false,
  });
}

export function listHistory(limit?: number | null): Promise<HistorySnapshot[]> {
  return invoke<HistorySnapshot[]>("list_history", {
    limit: limit ?? null,
  });
}

export function listTelemetryEvents(
  limit?: number | null,
): Promise<TelemetryEvent[]> {
  return invoke<TelemetryEvent[]>("list_telemetry_events", {
    limit: limit ?? null,
  });
}

export function generateReport(format: ReportFormat): Promise<string> {
  return invoke<string>("generate_report", { format });
}

export function onHealthUpdated(
  handler: (snapshot: HealthSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<HealthSnapshot>(HEALTH_UPDATED_EVENT, (event) => {
    handler(event.payload);
  });
}

export function isUninitialized(
  status: WorkspaceStatus | null | undefined,
): status is { kind: "uninitialized"; suggestedPath: string } {
  return status?.kind === "uninitialized";
}

export function filterCatalogueAssets(
  assets: readonly CatalogueAssetDto[],
  filter: CatalogueFilter,
): CatalogueAssetDto[] {
  const query = filter.query?.trim().toLowerCase() ?? "";
  const wantedType =
    filter.assetType && filter.assetType !== "all" ? filter.assetType : null;
  const wantedStatus =
    filter.status && filter.status !== "all" ? filter.status : null;

  return assets.filter((asset) => {
    if (wantedType && asset.assetType !== wantedType) {
      return false;
    }
    if (wantedStatus && asset.status !== wantedStatus) {
      return false;
    }
    if (query.length > 0) {
      const matchesQuery =
        asset.name.toLowerCase().includes(query) ||
        asset.path.toLowerCase().includes(query) ||
        asset.description.toLowerCase().includes(query);
      if (!matchesQuery) {
        return false;
      }
    }
    return true;
  });
}

export function summarizeSyncActions(report: SyncReport): SyncSummary {
  const total = report.actions.length;
  if (report.apply) {
    const actionable = report.actions.filter((action) => action.applied);
    return {
      mode: "applied",
      total,
      planned: 0,
      applied: actionable.length,
      skipped: total - actionable.length,
      actionable,
    };
  }

  const actionable = report.actions.filter(
    (action) => !action.applied && !action.action.startsWith("skip"),
  );
  return {
    mode: "dry-run",
    total,
    planned: actionable.length,
    applied: 0,
    skipped: total - actionable.length,
    actionable,
  };
}

export function profileIncludesAsset(
  profile: CatalogueProfileDto,
  asset: Pick<CatalogueAssetDto, "assetType" | "name">,
): boolean {
  const list =
    asset.assetType === "skill"
      ? profile.skills
      : asset.assetType === "agent"
        ? profile.agents
        : asset.assetType === "mcp"
          ? profile.mcp
          : [];
  return list.includes("*") || list.includes(asset.name);
}

export function deriveHealthSnapshot(
  overview: OverviewDto,
  budgetLimit: number | null,
): HealthSnapshot {
  const problems = overview.checks.problems.length;
  const driftedOrDangling = overview.doctor.per_harness.reduce(
    (sum, item) => sum + item.drifted + item.dangling,
    0,
  );
  const extraErrors = Math.max(
    0,
    overview.doctor.errors.length - driftedOrDangling,
  );
  const overBudget =
    budgetLimit !== null && overview.totalTokens > budgetLimit;

  if (problems > 0) {
    return {
      level: "error",
      problems,
      driftedOrDangling,
      overBudget,
      summary: `${problems} check problem(s)`,
    };
  }
  if (extraErrors > 0) {
    return {
      level: "error",
      problems,
      driftedOrDangling,
      overBudget,
      summary: `${extraErrors} harness error(s)`,
    };
  }
  if (driftedOrDangling > 0) {
    return {
      level: "drift",
      problems,
      driftedOrDangling,
      overBudget,
      summary:
        driftedOrDangling === 1
          ? "1 link drifted/dangling"
          : `${driftedOrDangling} links drifted/dangling`,
    };
  }
  if (overBudget) {
    return {
      level: "drift",
      problems,
      driftedOrDangling,
      overBudget,
      summary: "Context budget over limit",
    };
  }
  return {
    level: "ok",
    problems,
    driftedOrDangling,
    overBudget,
    summary: "All harnesses healthy",
  };
}

export function formatErrorMessage(err: unknown): string {
  if (typeof err === "string") {
    return err;
  }
  if (err instanceof Error && err.message) {
    return err.message;
  }
  try {
    return JSON.stringify(err);
  } catch {
    return String(err);
  }
}
