// What to do about the pre-commit hook, decided from facts instead of from git calls.
//
// The interesting case is "somebody already chose a hooks directory": silently writing
// core.hooksPath would drop their hooks, so that branch is a deliberate no-op.
export function plan({ hasHook, inGit, hooksPath }) {
  if (!hasHook) return { action: "skip", line: "no hooks/pre-commit in this repo — nothing to enable" };
  if (!inGit) return { action: "skip", line: "not a git repository — nothing to enable" };
  if (hooksPath === "hooks") {
    return { action: "done", line: "pre-commit hook already enabled (core.hooksPath = hooks)" };
  }
  if (hooksPath) return { action: "keep", line: `core.hooksPath is "${hooksPath}" — leaving it alone` };
  return { action: "enable", line: "core.hooksPath hooks" };
}
