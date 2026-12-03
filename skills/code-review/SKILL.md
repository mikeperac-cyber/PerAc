---
name: code-review
description: Use when reviewing a diff, branch or pull request before merge — find correctness, security and design problems, verify them against the code, and report them ordered by impact.
evals: none
---

# Code review

A review is not a style check and not a rubber stamp. Its job is to find the problems that
will cost someone later — a bug that ships, a security hole, a design that blocks the next
change — and to say them clearly enough that the author can act. A review full of
unverified guesses and nits trains authors to ignore reviews.

## When to use

- A diff, branch or pull request is about to merge.
- The change is in a critical path: auth, payments, data deletion, migrations, public API.
- Someone asks for a second pair of eyes, or you are about to merge your own work.
- The change is large or touches code you do not know.

Do not produce a full review for a typo fix or a one-line config change. Match the depth to
the risk: a small literal change needs a look, not a checklist.

## Steps

1. Read the change in context, not just the diff: the whole function, the callers, the tests
   that cover it. A diff can look correct and be wrong once you see the caller.
2. Read the commit messages and the description. They say what the author thinks they did,
   which is where the mismatch with what the code does usually shows up.
3. Check correctness first, in this order:
   - the input cases: empty, null, one item, many items, duplicate, too large
   - the boundaries: off-by-one, inclusive/exclusive ranges, pagination cursors
   - concurrency: shared state, races, double submission, retries that are not idempotent
   - failure paths: what happens when the call fails halfway, who cleans up
   - resource handling: leaks, unclosed handles, unbounded growth
4. Check security where the change touches a boundary:
   - untrusted input validated on the server, not only in the client
   - authorisation checked on the resource, not just authentication of the user
   - ownership scoped by the authenticated identity, never by a value from the request
   - secrets and tokens out of logs, errors, URLs and client bundles
   - injection through strings, templates, shell commands, SQL and paths
5. Check the design: does the change fit the codebase's patterns, or invent a second way to
   do the same thing? Does it move complexity somewhere it will be paid over and over? Is
   there an obvious simpler shape the author may have missed — and is that worth saying now
   or after merge?
6. Check tests: do they fail if the change is reverted? Are they testing behaviour, or are
   they testing the implementation? A test that passes for the wrong reason is worse than
   none.
7. Verify every finding before reporting it. Find the line, trace the path, or write the
   failing input. A finding you could not verify belongs as a question, clearly labelled.
8. Report ordered by impact, not by file order. For each finding: what goes wrong, the input
   or sequence that triggers it, the line, and the smallest fix. Say clearly which findings
   block merge and which are suggestions.
9. Say what you checked and found fine. A review that reports only problems is ambiguous —
   the author does not know whether the rest was checked.

## Output

```markdown
## Blocking
1. <file:line> — <what goes wrong> — trigger: <input/sequence> — fix: <smallest fix>

## Non-blocking
- <file:line> — <suggestion with reason>

## Checked, no issues
<correctness areas, security boundaries, tests>

## Not checked
<what you could not verify>
```

## Pitfalls

- Style nits presented as blocking. Mixing taste with safety teaches authors to skim.
- Unverified guesses. "This might race" without a sequence is noise; either find the
  sequence or ask.
- Reviewing the diff instead of the code. A correct diff in a wrong context is still wrong.
- Missing the missing test. A behaviour change with no test that would catch its reversal is
  a finding even when the code is right.
- Rewriting the change in review comments. Point at the smallest fix; leave the rewrite to the
  author or a follow-up.

Next in the pipeline: `skills/review-triage`.
