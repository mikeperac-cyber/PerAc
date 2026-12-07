# Evals

A skill or agent is a hypothesis: "this makes the agent better at X". An eval is the cheap
test of that hypothesis, and the only way to know which assets earn their context.

## Method

For each task in `evals/tasks/`:

1. **Baseline** — run the prompt with the asset not loaded.
2. **With asset** — run the same prompt with the skill loaded (or the work delegated to the agent).
3. Compare against the task's pass criteria. Record both runs in
   `evals/results/<task>-<date>.md`.

`perac eval run <task> --model <model>` drives steps 1 and 2 via Ollama: the prompt is
the same, and the second call loads the asset text as the system prompt, then grades both
outputs with an LLM-as-judge and writes `evals/results/<task>-<date>.md`.

Two clean wins keep the asset. Two losses mean rewriting its `description` (usually the
routing signal is wrong, not the content) or removing it. One win and one loss means the
description needs to be narrower.

## Recording

```bash
perac eval list                                         # list tasks in evals/tasks/
perac eval check                                        # validate tasks and results
perac eval run <task> --model llama3.2                  # run baseline + with-asset + judge
perac eval override <result> --verdict keep --note "…"  # record a human override
```

`perac eval run` calls Ollama for both runs and the judge, writing `evals/results/<task>-<date>.md`.
Use `perac eval override` when a human reviewer overrides the judge verdict. `perac check` states
missing eval coverage once at the end of a run (`--quiet` leaves notes out), and `perac usage --unused`
says whether any never-mentioned asset has a result.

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
perac route --check             # validate evals/routes/*.md without running
perac route                     # offline: counts shared words, calls no model
perac route --model qwen2.5:7b  # one Ollama call: the model routes every case
perac route --min 0.8           # exit 1 below that accuracy
```

prints what was missed and which pairs pull against each other (`skills/simplify ->
skills/code-review`). The offline router is a cheap hint — a miss there is worth reading,
not proof; a model run is the evidence. Write cases the way a person would ask, not by
copying the description, or the test only measures whether you can paste.

## Coverage

An asset needs a task, a result, or an explicit waiver: `evals: none` in its frontmatter.
`perac check` fails on an asset with none of the three — a waiver is a decision someone
wrote down, and silence is not. Add the waiver when you add the asset, then replace it
with a task the first time the asset is worth testing.

## Rules

- Keep `model:` and `harness:` the same in both runs. A win against another model, or
  the same model in another harness, says nothing about this one.
- One task tests one asset; do not chain unrelated checks into a single prompt.
- Criteria are observable: "names the correct skill folder", not "understands the repo".
- Keep tasks short and reusable; a task that depends on a specific file's current content
  goes stale.
- `perac eval run` calls the model and grades with an LLM judge; use `perac eval override`
  when human review disagrees with the judge verdict.
- Run only a skill: delegating to an agent is a different call.
- Results are local evidence; committing them is what makes the rule checkable.

## Files

```
evals/
├── tasks/<name>.md
├── routes/<name>.md           # prompt -> expected asset, for `perac route`
└── results/<name>-<date>.md   # the graded verdict; commit it when the run is real
```
