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

## Recording

```bash
node scripts/evals.mjs sheet <task>   # what to run, and the criteria
node scripts/evals.mjs record <task>  # create evals/results/<task>-<today>.md
```

`record` only creates the file; it never calls a model and never guesses an outcome. Fill
in one line per criterion for each run, then commit the result. `check.mjs` states the gap
once at the end of a run (`--quiet` leaves it out), and `scripts/usage.mjs --unused` says
once whether any never-mentioned asset has a result.

## Results format

```markdown
---
task: librarian-find
asset: skills/librarian
recorded: 2026-12-02
---

# librarian-find

## Baseline — skills/librarian not loaded
- <criterion>: pass/fail — <one line of what happened>

## With asset — skills/librarian loaded
- <criterion>: pass/fail — <one line of what changed>

## Verdict

- keep / narrow the description / remove
```

## Rules

- One task tests one asset; do not chain unrelated checks into a single prompt.
- Criteria are observable: "names the correct skill folder", not "understands the repo".
- Keep tasks short and reusable; a task that depends on a specific file's current content
  goes stale.
- This script does not call a model. The grading is yours.
- Results are local evidence; committing them is what makes the rule checkable.

## Files

```
evals/
├── tasks/<name>.md
└── results/<name>-<date>.md   # local evidence; commit it when the run is real
```
