import { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  saveSettings,
  type AppSettings,
  type ProviderKind,
} from "../api";
import { parseStaleDaysDraft } from "../views/viewHelpers";

interface SettingsModalProps {
  open: boolean;
  settings: AppSettings;
  onClose: () => void;
  onSaved: (saved: AppSettings, workspaceChanged: boolean) => Promise<void>;
  onError: (err: unknown) => void;
}

export function SettingsModal({
  open,
  settings,
  onClose,
  onSaved,
  onError,
}: SettingsModalProps) {
  const [workspacePath, setWorkspacePath] = useState(settings.workspacePath);
  const [provider, setProvider] = useState<ProviderKind>(settings.provider);
  const [ollamaUrl, setOllamaUrl] = useState(settings.ollamaUrl);
  const [apiUrl, setApiUrl] = useState(settings.apiUrl ?? "");
  const [budgetLimitDraft, setBudgetLimitDraft] = useState(
    settings.budgetLimit !== null ? String(settings.budgetLimit) : "",
  );
  const [staleDaysDraft, setStaleDaysDraft] = useState(
    String(settings.staleDays),
  );
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!open) {
      return;
    }
    setWorkspacePath(settings.workspacePath);
    setProvider(settings.provider);
    setOllamaUrl(settings.ollamaUrl);
    setApiUrl(settings.apiUrl ?? "");
    setBudgetLimitDraft(
      settings.budgetLimit !== null ? String(settings.budgetLimit) : "",
    );
    setStaleDaysDraft(String(settings.staleDays));
  }, [open, settings]);

  useEffect(() => {
    if (!open) {
      return;
    }
    const handleKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !saving) {
        onClose();
      }
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [open, saving, onClose]);

  if (!open) {
    return null;
  }

  const parsedStaleDays = parseStaleDaysDraft(staleDaysDraft);
  const trimmedBudget = budgetLimitDraft.trim();
  const budgetValid =
    trimmedBudget === "" ||
    (/^\d+$/.test(trimmedBudget) &&
      Number.parseInt(trimmedBudget, 10) >= 1 &&
      Number.isSafeInteger(Number.parseInt(trimmedBudget, 10)));

  const parsedBudgetLimit =
    trimmedBudget === ""
      ? null
      : budgetValid
        ? Number.parseInt(trimmedBudget, 10)
        : null;

  const canSave =
    !saving &&
    workspacePath.trim().length > 0 &&
    parsedStaleDays !== null &&
    budgetValid;

  async function handleBrowseWorkspace() {
    try {
      const picked = await openDialog({
        directory: true,
        multiple: false,
        title: "Choose PerAc Workspace Directory",
      });
      if (typeof picked === "string" && picked) {
        setWorkspacePath(picked);
      }
    } catch (err) {
      onError(err);
    }
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!canSave || parsedStaleDays === null) {
      return;
    }
    setSaving(true);
    try {
      const nextWorkspace = workspacePath.trim();
      const workspaceChanged = nextWorkspace !== settings.workspacePath;
      const saved = await saveSettings({
        workspacePath: nextWorkspace,
        provider,
        ollamaUrl: ollamaUrl.trim() || "http://127.0.0.1:11434",
        apiUrl: apiUrl.trim() ? apiUrl.trim() : null,
        budgetLimit: parsedBudgetLimit,
        staleDays: parsedStaleDays,
      });
      await onSaved(saved, workspaceChanged);
      onClose();
    } catch (err) {
      onError(err);
    } finally {
      setSaving(false);
    }
  }

  return (
    <div
      className="modal-backdrop"
      role="presentation"
      onClick={(e) => {
        if (e.target === e.currentTarget && !saving) {
          onClose();
        }
      }}
    >
      <div
        className="modal-card"
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-modal-title"
      >
        <div className="modal-header">
          <div>
            <h2 id="settings-modal-title" className="section-title">
              PerAc Settings
            </h2>
            <p className="section-subtitle">
              Persisted to your local PerAc desktop settings configuration.
            </p>
          </div>
          <button
            type="button"
            className="btn btn-sm btn-ghost"
            disabled={saving}
            onClick={onClose}
          >
            Close
          </button>
        </div>

        <form className="modal-form" onSubmit={(e) => void handleSubmit(e)}>
          <div className="field-stack">
            <label className="control-label" htmlFor="settings-workspace">
              Workspace Path
            </label>
            <div className="toolbar-group">
              <input
                id="settings-workspace"
                type="text"
                className="input input-grow mono"
                value={workspacePath}
                disabled={saving}
                onChange={(e) => setWorkspacePath(e.target.value)}
              />
              <button
                type="button"
                className="btn"
                disabled={saving}
                onClick={() => void handleBrowseWorkspace()}
              >
                Browse…
              </button>
            </div>
          </div>

          <div className="two-col-grid">
            <div className="field-stack">
              <label className="control-label" htmlFor="settings-provider">
                Default LLM Provider
              </label>
              <select
                id="settings-provider"
                className="select"
                value={provider}
                disabled={saving}
                onChange={(e) => setProvider(e.target.value as ProviderKind)}
              >
                <option value="ollama">Ollama</option>
                <option value="openai-compat">OpenAI-compatible</option>
              </select>
            </div>

            <div className="field-stack">
              <label className="control-label" htmlFor="settings-ollama-url">
                Ollama Base URL
              </label>
              <input
                id="settings-ollama-url"
                type="text"
                className="input mono"
                value={ollamaUrl}
                disabled={saving}
                onChange={(e) => setOllamaUrl(e.target.value)}
                placeholder="http://127.0.0.1:11434"
              />
            </div>
          </div>

          <div className="field-stack">
            <label className="control-label" htmlFor="settings-api-url">
              OpenAI-Compatible API URL (optional)
            </label>
            <input
              id="settings-api-url"
              type="text"
              className="input mono"
              value={apiUrl}
              disabled={saving}
              onChange={(e) => setApiUrl(e.target.value)}
              placeholder="http://127.0.0.1:1234/v1"
            />
          </div>

          <div className="two-col-grid">
            <div className="field-stack">
              <label className="control-label" htmlFor="settings-budget-limit">
                Standing Context Budget Limit (tokens, blank = unlimited)
              </label>
              <input
                id="settings-budget-limit"
                type="number"
                min={1}
                className="input mono"
                value={budgetLimitDraft}
                disabled={saving}
                onChange={(e) => setBudgetLimitDraft(e.target.value)}
                placeholder="800"
              />
              {!budgetValid && (
                <span className="field-hint-err">
                  Enter a positive whole number or leave blank for no limit.
                </span>
              )}
            </div>

            <div className="field-stack">
              <label className="control-label" htmlFor="settings-stale-days">
                Default Stale Asset Window (days)
              </label>
              <input
                id="settings-stale-days"
                type="number"
                min={1}
                max={3650}
                className="input mono"
                value={staleDaysDraft}
                disabled={saving}
                onChange={(e) => setStaleDaysDraft(e.target.value)}
                placeholder="90"
              />
              {parsedStaleDays === null && (
                <span className="field-hint-err">
                  Enter a whole number between 1 and 3650.
                </span>
              )}
            </div>
          </div>

          <div className="modal-footer">
            <button
              type="button"
              className="btn"
              disabled={saving}
              onClick={onClose}
            >
              Cancel
            </button>
            <button
              type="submit"
              className="btn btn-primary"
              disabled={!canSave}
            >
              {saving ? "Saving…" : "Save Settings"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
