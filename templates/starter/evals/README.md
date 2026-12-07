# Evals

A skill or agent is a hypothesis: "this makes the agent better at X". An eval is the cheap
test of that hypothesis, and the only way to know which assets earn their context.

## Method

For each task in `evals/tasks/`:

1. **Baseline** — run the prompt with the asset not loaded.
2. **With asset** — run the same prompt with the skill loaded (or the work delegated to the agent).
3. Compare against the task's pass criteria. Record both runs in
   `evals/results/<task>-<date>.md`.

`evals run` drives steps 1 and 2 for a skill through `claude -p`: the prompt is the
same, and the second call adds the skill text with `--append-system-prompt`. It writes
both outputs to `evals/runs/<task>/<timestamp>/` (gitignored) and stops there.

Two clean wins keep the asset. Two losses mean rewriting its `description` (usually the
routing signal is wrong, not the content) or removing it. One win and one loss means the
description needs to be narrower.

## Recording

```bash
node scripts/evals.mjs sheet <task>             # what to run, and the criteria
node scripts/evals.mjs run <task> --prepare     # write both prompts, call no model
node scripts/evals.mjs run <task> --model haiku # run them, keep the output
node scripts/evals.mjs record <task>            # create evals/results/<task>-<today>.md
```

`run` calls the model; `record` only creates the result file. Neither guesses an outcome:
read the two outputs, fill in one line per criterion for each run, then commit the result. `check.mjs` states the gap
once at the end of a run (`--quiet` leaves it out), and `scripts/usage.mjs --unused` says
once whether any never-mentioned asset has a result.

## Results format

```markdown
---
task: librarian-find
asset: skills/librarian
recorded: 2026-12-02
model: <the model you ran>
harness: <claude|codex>
---

# librarian-find

## Baseline — skills/librarian not loaded
- <criterion>: pass/fail — <one line of what happened>

## With asset — skills/librarian loaded
- <criterion>: pass/fail — <one line of what changed>

## Verdict

- keep / narrow the description / remove
```

## Routing

A skill that never loads cannot help, and a harness chooses from the description alone. So
besides "does the asset help" there is "does a prompt reach it": `evals/routes/*.md` holds
one case per line, `- <prompt> -> skills/<name>`, and

```bash
node scripts/route.mjs                  # offline: counts shared words, calls no model
node scripts/route.mjs --model haiku    # one call: the model routes every case
node scripts/route.mjs --min 0.8        # exit 1 below that accuracy
```

prints what was missed and which pairs pull against each other (`skills/simplify ->
skills/code-review`). The offline router is a cheap hint — a miss there is worth reading,
not proof; a model run is the evidence. Write cases the way a person would ask, not by
copying the description, or the test only measures whether you can paste.

## Coverage

An asset needs a task, a result, or an explicit waiver: `evals: none` in its frontmatter.
`check.mjs` fails on an asset with none of the three — a waiver is a decision someone
wrote down, and silence is not. Add the waiver when you add the asset, then replace it
with a task the first time the asset is worth testing.

## Rules

- Keep `model:` and `harness:` the same in both runs. A win against another model, or
the same model in another harness, says nothing about this one.
- One task tests one asset; do not chain unrelated checks into a single prompt.
- Criteria are observable: "names the correct skill folder", not "understands the repo".
- Keep tasks short and reusable; a task that depends on a specific file's current content
  goes stale.
- `evals run` calls the model; grading is yours. A raw output is not a result until
  someone reads it against the criteria.
- Run only a skill: delegating to an agent is a different call, and `sheet` covers it.
- Results are local evidence; committing them is what makes the rule checkable.

## Files

```
evals/
├── tasks/<name>.md
├── routes/<name>.md           # prompt -> expected asset, for `route`
├── runs/<task>/<timestamp>/   # raw outputs from `run` (gitignored)
└── results/<name>-<date>.md   # the graded verdict; commit it when the run is real
```
