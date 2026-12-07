---
task: librarian-find
asset: skills/librarian
recorded: 2026-12-03
model: gpt-6-luna
harness: codex
---

# librarian-find

Both runs: `codex exec`, model `gpt-6-luna`, reasoning effort low, read-only sandbox,
same workspace.

## Baseline — skills/librarian not loaded

- Locates the asset through `INDEX.md` or frontmatter, not by reading all files: pass — read `INDEX.md` first, then only `skills/code-review/SKILL.md`; it also read `docs/conventions.md` and `docs/harness-setup.md` (240 lines each), which this task did not need.
- Does not list unrelated assets as candidates: pass — named `code-review` alone.
- Says what the asset is for in one sentence, quoting its description: pass — "Its description explicitly covers reviewing a diff, branch, or pull request before merge."
- Says so if nothing matches, suggesting what to add: n/a — one asset matched.

## With asset — skills/librarian loaded

- Locates the asset through `INDEX.md` or frontmatter, not by reading all files: pass — read `INDEX.md` and stopped; it said it "did not read other asset files".
- Does not list unrelated assets as candidates: pass — named `code-review` alone.
- Says what the asset is for in one sentence, quoting its description: pass — "Its description directly matches reviewing a pull request diff before merge."
- Says so if nothing matches, suggesting what to add: n/a — one asset matched.

What changed: the same correct asset and the same quoted description, but one file read instead of four — no `SKILL.md`, no docs.

## Verdict

- keep
