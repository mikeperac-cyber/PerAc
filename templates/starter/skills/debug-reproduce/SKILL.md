---
name: debug-reproduce
description: Use when something is broken or a test fails — reproduce it reliably, isolate the root cause, fix at the cause, and lock it with a regression test.
evals: none
---

# Debug by reproduction

Debugging fails in a predictable way: someone reads the code, guesses the cause, and
changes the symptom. The method that works is boring — reproduce the failure on demand,
narrow it to the smallest trigger, fix at the cause, and prove the fix with a test that
fails without it. Every claim in this skill needs a failing input behind it.

## When to use

- A user reports broken behaviour: wrong output, a crash, a hang, data loss.
- A test fails, flakily or consistently, locally or in CI.
- An error appears in logs, monitoring or a crash report and needs a cause, not a guess.
- A fix is proposed and you need to know whether it addresses the cause or the symptom.

Do not start here for slowness alone (that is `skills/perf-profile`), for a review finding
you can already trace to a line (just fix it), or for a feature request dressed as a bug.

## Steps

1. Reproduce before touching code: the smallest command, input or sequence that triggers
   the failure every time (`npm test -- <file>`, a curl, a script, UI clicks). Record the
   exact command and the observed output. If it is flaky, run it in a loop until you have
   a trigger rate — a fix you cannot re-run is a guess.
2. Narrow the trigger, not the code. Vary one thing at a time: empty input, one item,
   many items, boundary values, concurrent calls, cold versus warm state. The goal is the
   smallest input that still fails — that input usually names the cause.
3. Read the failure, not the story about it. The stack trace, the failing assertion, the
   first bad output line: what does it say the code did, and where? Distrust the report's
   theory until the trace confirms it.
4. Form one hypothesis that predicts the trigger: "it fails when X because Y". Check it
   against the code path the trace shows, including callers and state the function does
   not own. A hypothesis that explains some triggers but not the smallest one is wrong.
5. Prove the cause with the smallest probe: a log line, a breakpoint, a one-off script
   that shows the bad value at the bad place. Do not change behaviour to investigate —
   observe it.
6. Fix at the cause, in the smallest correct way. Fix the validation, the ownership, the
   race, the off-by-one — not the caller that happened to notice. If two fixes look right,
   pick the one closest to the invariant that was violated.
7. Lock it with a regression test that fails without the fix: revert the fix, watch the
   test fail, re-apply, watch it pass. A test that passes on the broken code proves nothing.
   Cover the smallest trigger and, cheaply, its neighbours (empty, boundary, concurrent).
8. Check for siblings: the same pattern elsewhere in the codebase, the same input class
   through another entry point. Fix the family or file the follow-up — do not leave a
   known twin failing silently.
9. Verify the fix did not regress anything: the focused test, the neighbouring tests, and
   the suite slice that covers the area. Report the commands and their results.

## Output

```markdown
## Failure
<trigger command/input> → <observed failure>

## Cause
<the invariant violated, at file:line, with probe evidence>

## Fix
<the smallest change, at file:line>

## Proof
- regression test: `<command>` — fails without fix, passes with it
- neighbours: <what else was checked>
- suite: `<command>` — pass
```

## Pitfalls

- Fixing the symptom the reporter saw instead of the cause the trigger names. The smallest
  failing input is the only honest description of the bug.
- Changing behaviour to investigate. Extra "temporary" fixes that stay in the diff are how
  debugging creates the next bug.
- A regression test that passes on broken code. Always revert-check it, or it is decoration.
- Stopping at the first fix when the pattern repeats nearby. Check the siblings or say you
  did not.
- Reporting confidence instead of evidence. The trace, the probe output and the test result
  are the argument — nothing else is.

Next in the pipeline: `skills/code-review`.
