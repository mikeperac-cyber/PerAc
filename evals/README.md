# Evals

A skill or agent is a hypothesis: "this makes the agent better at X". An eval is the cheap
test of that hypothesis, and the only way to know which assets earn their context.

## Method

For each task in `evals/tasks/`:

1. **Baseline** — run the prompt with the asset not loaded.
2. **With asset** — run the same prompt with the skill loaded (or the work delegated to the agent).
3. Compare against the task's pass criteria. Record both runs in
   `evals/results/<task>-<date>.md`.

Two clean wins keep the asset. Two losses mean rewriting its `description` (usually the
routing signal is wrong, not the content) or removing it. One win and one loss means the
description needs to be narrower.

## Rules

- One task tests one asset; do not chain unrelated checks into a single prompt.
- Criteria are observable: "names the correct skill folder", not "understands the repo".
- Keep tasks short and reusable; a task that depends on a specific file's current content
  goes stale.
- This script does not call a model. `node scripts/evals.mjs sheet <task>` prints what to
  run; the grading is yours.

## Files

```
evals/
├── tasks/<name>.md
└── results/<name>-<date>.md   # local evidence; optional to commit
```
