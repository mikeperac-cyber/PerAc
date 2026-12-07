# Agent skills

Generated from the PerAc workspace — edit the skills there, not this file. Each section says
when to use it; load the matching one instead of improvising the procedure.

- **code-review** (skill) — Use when reviewing a diff, branch or pull request before merge — find correctness, security and design problems, verify them against the code, and report them ordered by impact.
- **debug-reproduce** (skill) — Use when something is broken or a test fails — reproduce it reliably, isolate the root cause, fix at the cause, and lock it with a regression test.
- **design-contract** (skill) — Use when adding or changing a boundary other code depends on — pin down the API, data shapes, error behaviour and ownership before writing the implementation.
- **experiment-branch** (skill) — Use when the best approach is unclear and wrong guesses are expensive — run parallel attempt branches in git worktrees or scratch folders, compare them on the same criteria, keep the winner and delete the losers.
- **idea-diverge** (skill) — Use when a direction is chosen too early or the obvious approach feels weak — generate several genuinely different candidate approaches, score them against the real constraints, and recommend one with its trade-offs.
- **implementation-plan** (skill) — Use when a change spans several files, steps or people — produce an ordered, verifiable implementation plan with the first concrete step, risks and stop conditions.
- **librarian** (skill) — Use when a task might already have a skill, sub-agent or MCP server in the PerAc workspace — find and load the matching asset instead of improvising the procedure.
- **perf-profile** (skill) — Use when code is slow or a speedup is claimed — measure a baseline first, locate the real bottleneck, change one thing, then re-measure to prove the gain or revert.
- **problem-frame** (skill) — Use when a request is vague, overloaded or already assumes a solution — turn it into a problem statement with constraints, success criteria and explicit non-goals before any design or code.
- **release-notes** (skill) — Use when shipping a change that needs user-facing release notes — turn merged commits and diffs into grouped notes with highlights, breaking changes and upgrade steps.
- **review-triage** (skill) — Use when you receive review feedback or a pile of findings — verify each claim, fix what is real, push back with evidence on what is not, and leave a record of the decisions.
- **simplify** (skill) — Use when code works but is harder to change than it should be — remove accidental complexity in small verified steps and prove behaviour is unchanged instead of rewriting.
- **ui-design** (skill) — Use when a screen, flow or component must be designed before it is built — specify layout, states, copy and interaction so implementation has no open visual questions.
- **asset-auditor** (agent) — Use when a skill, agent, MCP server or plugin was just added or changed — audit it against this repo's rules and its neighbours before it is committed, and return a fix list.

---

## code-review

_Use when reviewing a diff, branch or pull request before merge — find correctness, security and design problems, verify them against the code, and report them ordered by impact._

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

---

## debug-reproduce

_Use when something is broken or a test fails — reproduce it reliably, isolate the root cause, fix at the cause, and lock it with a regression test._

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

---

## design-contract

_Use when adding or changing a boundary other code depends on — pin down the API, data shapes, error behaviour and ownership before writing the implementation._

# Design contract

Every boundary someone else codes against — an exported function, a module, an HTTP endpoint,
a database table, a message on a queue — is a promise. Writing the promise down before the
implementation does two things: it exposes design problems while they are cheap, and it lets
callers and implementation proceed in parallel without guessing.

## When to use

- New public surface: an endpoint, an exported module, a schema, a CLI command, an event.
- A change to existing surface that other code already depends on.
- Work split across people or sessions where both sides must agree before coding.
- A boundary you will not be able to change later without a migration.

Skip it for code that is private to one file and has one caller you are also editing. The
contract's value is proportional to how many places have to agree with it.

## Steps

1. Name the boundary and its owners: who calls it, who implements it, who owns the data
   behind it. If two teams own one table, that is a design problem to fix now.
2. Write the shape in the narrowest notation that is unambiguous — TypeScript types, a JSON
   example, a SQL `CREATE TABLE`, an OpenAPI snippet, a protobuf message. Choose real field
   names and real types, and include one filled-in example, not just the schema.
3. Decide what "absent" means everywhere: missing field vs `null` vs empty list vs `0`. This
   is where most boundary bugs live, and the answer must be one answer.
4. Write the error contract: what can fail, in what shape the failure arrives (error type,
   status code, error body), which failures are retryable, and what the caller is expected to
   do about each. "Throws on failure" is not a contract.
5. Decide versioning and change policy: is this additive-only, is a breaking change allowed,
   is there a deprecation window? If a field must never disappear, say so.
6. Check the contract against the constraints from `problem-frame`: does it need data the
   system does not have, a round trip that is too expensive, a permission that does not exist?
7. Write it down where callers will see it: the module's doc comment, the OpenAPI file, the
   schema file. A contract in a chat message is a contract nobody will find.
8. Get agreement from whoever will implement or consume it before building. If that is only
   you, state it in the plan as settled.

## Output

```markdown
## Boundary
<name> — callers: <who>, owner: <who>

## Shape
```ts
<types, with one filled example>
```

## Absent / empty
<one answer per field class>

## Errors
| failure | shape | retryable | caller should |
| --- | --- | --- | --- |

## Change policy
<additive-only / breaking allowed after X / deprecation window>
```

## Pitfalls

- Writing the shape after the code. Then the contract describes an accident instead of
  deciding one.
- Types with no example. A filled example catches ambiguity that types hide.
- An error contract that lists only expected failures. What happens on timeout, on partial
  write, on duplicate submission?
- A contract that quietly assumes the caller validates. Say who validates and what happens when
  they do not.
- Letting the implementation drift from the written contract without updating it. Then the
  contract becomes a lie that misleads the next reader.

Next in the pipeline: `skills/implementation-plan`.

---

## experiment-branch

_Use when the best approach is unclear and wrong guesses are expensive — run parallel attempt branches in git worktrees or scratch folders, compare them on the same criteria, keep the winner and delete the losers._

# Experiment branching

Some questions are cheaper to answer by building than by arguing. When two approaches each
look plausible and the cost of choosing wrong is a day of rework, build both small and let the
evidence decide. The discipline that makes this safe is that every branch is measured on the
same criteria and every loser is deleted.

## When to use

- Two or three approaches survive `idea-diverge` and the deciding factor is how they feel in
  real code: API ergonomics, migration pain, performance, diff size.
- The risk is in the unknown, not the known: a library behaves differently than documented,
  a schema change breaks more callers than expected.
- The work is valuable enough to justify two or three times the exploration cost.

Do not branch for reversible, one-file decisions — just make the call and move on. Branching
multiplies cost, and it only pays when uncertainty is real and expensive.

## Steps

1. Write the comparison criteria first, copied from the framing: the checks that decide the
   winner. Criteria written after the code exists become rationalisations.
2. Cap the number of branches. Two or three, never more. More branches mean less time on each
   and a weaker comparison.
3. Create one branch per attempt from the same base commit, in separate worktrees so you can
   switch without stashing:
   ```bash
   git worktree add ../wt-attempt-a -b attempt/a <base>
   git worktree add ../wt-attempt-b -b attempt/b <base>
   ```
   Scratch folders outside git are fine for throwaway spikes, but then the winner has to be
   reimplemented cleanly — account for that cost.
4. Implement each attempt to the same depth: enough to run the criteria, no more. A branch
   that stops at a sketch cannot be compared on performance or diff size.
5. Run the same criteria on every branch, with the same commands and inputs. Record the raw
   numbers and the diff sizes, not impressions. Where a criterion is qualitative, write one
   sentence per branch in the same words.
6. Pick the winner against the criteria. If the winner is not clear, say so and pick on the
   tiebreaker you wrote down in advance; a coin-flip with a written reason beats another
   round of branches.
7. Merge or rebase the winner onto the base. Delete the losing branches and their worktrees —
   stale attempts become confusing history and wasted disk:
   ```bash
   git worktree remove ../wt-attempt-b && git branch -D attempt/b
   ```
8. Report what was learned, including what the losers taught you that the winner does not
   contain. That knowledge is often the real value of the exercise.

## Output

```markdown
## Question
<the uncertainty being resolved>

## Criteria
- <measurable check>

## Results
| Criterion | A | B |
| --- | --- | --- |

## Winner
B — <reason>. Kept on `attempt/b`, merged into `<base>`.
## Deleted
attempt/a (learned: <one line>)
```

## Pitfalls

- Comparing on different bases or different inputs. Two attempts measured differently cannot
  be ranked.
- Letting one branch drift into scope the others do not have. Trim it or drop it.
- Keeping the losers "in case". If the winner is wrong later, rebuild — a stale branch is
  rarely the shortcut it looks like.
- Spiking in a scratch folder and shipping the spike. The winner still needs review and tests
  on the real branch.

Next in the pipeline: `skills/design-contract`.

---

## idea-diverge

_Use when a direction is chosen too early or the obvious approach feels weak — generate several genuinely different candidate approaches, score them against the real constraints, and recommend one with its trade-offs._

# Idea divergence

The first idea is usually the one that was already in the room. Divergence is not
brainstorming for its own sake; it is insurance against committing to an approach before you
know what the alternatives cost. The deliverable is a short comparison and a recommendation,
not a list of options dumped on the user.

## When to use

- A solution was proposed before the problem was framed (run `problem-frame` first if needed).
- The obvious approach has a known smell: a new dependency, a rewrite, a bigger abstraction.
- The change is expensive enough that a wrong direction wastes days.
- The user asks "is there a better way?" — that is this skill, explicitly.

Do not run it for mechanical changes with one sane shape (rename a field, add a log line). The
value of divergence comes from real alternatives; forcing three fake options is worse than one
honest recommendation.

## Steps

1. Restate the problem, constraints and success criteria from the framing in two lines. If
   there is no framing, write those two lines yourself now.
2. Generate candidates that differ in kind, not in detail. Useful axes:
   - **Where the change lands**: in the caller, in the callee, in a new layer, in config/data.
   - **When it happens**: now at request time, at build time, in a background job, lazily.
   - **How much it owns**: reuse an existing thing, extend an existing thing, build new.
   - **What it gives up**: a feature, a guarantee, a platform, performance.
   Detail variants ("loop or map", "class or function") are not alternatives — collapse them.
3. Add the do-nothing option and the smallest possible version. Both are legitimate and
   sometimes win: "do nothing" names the real cost of the change, and the smallest version
   often reveals the problem was smaller than assumed.
4. For each candidate, write the cost honestly: files and systems touched, new dependencies,
   migration or data risk, who has to maintain it, what becomes harder later, and how
   reversible it is. A candidate with no cost written is not yet a candidate.
5. Score against the success criteria from the framing, not against taste. If a candidate fails
   a hard constraint, cut it and say why — do not keep it as a "maybe".
6. Recommend one, with the runner-up and the condition under which you would switch. "B unless
   the service already has a queue; then C" is more useful than a ranking table alone.
7. Show the recommendation and the reason before writing code. If the user has a strong
   preference that contradicts the analysis, take it — they know context you do not.

## Output

```markdown
## Problem (restated)
<two lines>

## Candidates
### A — <name, one line>
- cost: <files/systems, deps, risk, maintenance>
- fails/passes: <hard constraint or criterion>

### B — ...

## Recommendation
B, because <reason tied to a criterion>.
Switch to C if <condition>.
```

## Pitfalls

- Three names for one idea. "Extract a service", "make it a package", "split the module" may
  be the same move at different sizes.
- Scoring by familiarity. The approach you have written before is not automatically cheaper;
  say what it actually costs here.
- Recommending the biggest option because it is "more correct". Correctness lives in the
  success criteria; a smaller change that meets them wins.
- Diverging forever. Two rounds is plenty: generate, score, recommend, move on.

Next in the pipeline: `skills/experiment-branch`.

---

## implementation-plan

_Use when a change spans several files, steps or people — produce an ordered, verifiable implementation plan with the first concrete step, risks and stop conditions._

# Implementation plan

A plan is not a restatement of the work. Its job is to make the order obvious, make every
step verifiable, and make it clear when to stop and ask. A good plan lets someone else pick
up the work and lets you notice halfway through that an assumption was wrong.

## When to use

- The change touches three or more files, or more than one system (code, schema, config).
- The work needs a migration, a data change, or a coordinated deploy.
- Someone else will implement or review it, or it spans sessions.
- The order matters: later steps depend on earlier ones.
- You are unsure enough that writing the steps would expose the uncertainty.

Skip it for a one-file change with one obvious step. A plan for "rename this function" is
ceremony, and ceremony trains people to ignore plans.

## Steps

1. Take the problem, constraints, success criteria and chosen approach from the earlier
   skills. If any are missing and the change is big enough to need a plan, fill them in now —
   a plan built on an unframed problem plans the wrong work confidently.
2. Decide the shape of the end state first: what exists when this is done — files, endpoints,
   tables, behaviour. Then the steps are a path to that shape, not a grab bag.
3. Order steps so each one leaves the tree working: no step depends on a step three lines
   later, and no step leaves tests red for long. Where a big change cannot land in one piece,
   plan a temporary compatibility path (both old and new exist) and a step that removes it.
4. Make every step verifiable: name the command or observation that proves the step worked —
   a test that goes green, a response with the right body, a page that loads, a migration that
   applies and rolls back. A step with no check is a hope.
5. Make each step small enough to review and revert alone. If a step would be a 600-line
   diff, split it.
6. Write the first step concretely: the file, the function, the exact first edit. The plan
   should let someone start without deciding anything.
7. List the risks with their signals: what could be wrong (a library behaves differently, a
   caller we did not find, data that does not fit), how you would notice (a failing test, an
   unexpected diff), and what you would do. Risks without signals are decoration.
8. Write the stop conditions: the points where the plan assumes something and you should stop
   and ask instead of pushing on. "If the schema needs a backfill, stop and confirm the
   window" is worth more than a section on "communication".
9. Keep the plan in a file or an issue, not only in chat, and tick steps off as they land so
   the next reader knows where the work actually stands.

## Output

```markdown
## End state
<what exists when done>

## Steps
1. <action> — verify: `<command>` / <observation>
2. ...

## Risks
- <risk> — signal: <how you'd notice> — response: <what you'd do>

## Stop and ask
- <condition>
```

## Pitfalls

- A plan that is a list of topics ("update the API, fix the tests, update docs") with no
  order and no checks. That is a wish list.
- Steps that are all in one commit. Then the plan does not describe how the work lands.
- A migration with no backfill plan and no rollback. The plan is where that gap is cheap to
  find.
- Planning past the uncertainty instead of naming it. If step 4 might be impossible, say so in
  the risks, not in a footnote.
- Never updating the plan. A stale tick list misleads worse than no plan.

Next in the pipeline: `skills/code-review`.

---

## librarian

_Use when a task might already have a skill, sub-agent or MCP server in the PerAc workspace — find and load the matching asset instead of improvising the procedure._

# Librarian

This workspace holds reusable skills, sub-agents and MCP servers. Before solving a task
from scratch, check whether one already exists.

## When to use

- The task is a procedure you have likely done before (reviewing, releasing, drafting,
  debugging a familiar class of problem).
- The user mentions a tool or workflow that sounds like it belongs to this workspace.
- You are about to invent a long procedure that a short skill might already describe.

Skip it for one-off work on the current files, where no reusable procedure is involved.

## Find the asset

Work from the index down; do not read every file.

1. Read `INDEX.md` — one row per asset with its description.
2. If nothing obvious matches, search the descriptions only:
   `grep -i "<keyword>" INDEX.md`, then `grep -rl -i "<keyword>" skills/*/SKILL.md agents/*.md`.
3. Read the `SKILL.md` or agent file of the single best match.
4. If two match, read both frontmatter blocks and pick by `description`, not by name.

## Use it

- A **skill**: follow its `## Steps`. Run its scripts from the skill's own folder, so
  relative paths resolve (`node skills/<name>/scripts/<script>.mjs`).
- An **agent**: delegate with the agent's name and a prompt containing the concrete inputs
  it needs — it does not see this conversation.
- An **MCP server**: it must be registered with the harness first; check with
  `node scripts/mcp-test.mjs` before assuming its tools are available.

## Rules

- Load only what the task needs; never paste the repo into context.
- The asset's instructions apply to its scope — if the task drifts outside it, stop
  following it and say so.
- If nothing matches, say what you looked for and offer to add an asset, rather than
  silently doing the work twice.
- If an asset is wrong or stale, fix it in this repo instead of working around it.

---

## perf-profile

_Use when code is slow or a speedup is claimed — measure a baseline first, locate the real bottleneck, change one thing, then re-measure to prove the gain or revert._

# Performance profiling

Performance work fails in a predictable way: someone optimises the part they can see, on a
machine that is not the slow one, and reports a speedup nobody measured. The method that
works is boring — measure, find the real cost, change one thing, measure again, keep or revert
on the number. Every claim in this skill needs a number behind it.

## When to use

- A user says something is slow: a page, an endpoint, a query, a build, a test run.
- You are about to claim a speedup or "optimise" something.
- A change is performance-sensitive by nature (hot loop, per-request path, large data).
- A regression is suspected after a change.

Do not start here for correctness bugs that merely look slow to you. And do not optimise
without a target: "faster" is not a criterion until it has a number and a workload.

## Steps

1. Define the measurement before touching code: the workload (input size, data shape, warm or
   cold cache), the metric (wall time, p95, queries per request, allocations), and the target
   ("p95 under 200 ms for 10k rows"). A metric chosen afterwards can always be made to look
   better.
2. Measure the baseline on a realistic environment, not a toy one. Use the project's own
   tooling first: `hyperfine` for commands, the test suite's timing, browser performance
   panel or `console.time`, database `EXPLAIN ANALYZE`, a profiler (`node --prof`, `py-spy`,
   `perf`, `pprof`). Record the command and the raw numbers.
3. Take the baseline more than once. Separate noise from signal: if two runs differ by more
   than the change you expect, the measurement is too noisy to prove anything yet.
4. Find where the time actually goes. Read the profile rather than guessing: the hottest
   function, the slowest query, the largest allocation, the longest network round trip.
   Guessing is how people optimise a function that is 2% of the time.
5. Check the obvious structural costs before micro-optimising: N+1 queries, work repeated per
   request, missing index, data loaded that is never used, a synchronous call in a hot path,
   serialisation of large payloads. These are usually the real wins.
6. Change one thing. One. If you change two, you cannot attribute the result, and if the
   result is bad you cannot tell which change to revert.
7. Re-measure with the same workload and the same command. Report before and after with the
   number, and the delta as a percentage. If the gain is within noise, say so — that is not a
   speedup, it is a measurement.
8. Keep the change only if the number improves and nothing else regresses. Revert otherwise,
   and write down what you learned; a reverted experiment with a number is useful knowledge.
9. Check the cost of the change: more memory, more complexity, a cache that can go stale, a
   new dependency. A speedup that makes the code much harder to change is a trade, not a win,
   and the trade should be stated.

## Output

```markdown
## Target
<metric> <number> on <workload>

## Baseline
`<command>` → <number> (n runs, spread)

## Bottleneck
<profile evidence: the hot path / slow query / repeated work>

## Change
<one change>

## After
`<command>` → <number> (<delta>%)

## Verdict
kept / reverted — <reason>, cost: <memory/complexity/deps>
```

## Pitfalls

- Claiming a speedup from a single run, or from a run on different data. Numbers are only
  comparable on the same workload.
- Optimising the visible code instead of the hot code. The profile is the only source of
  truth about where time goes.
- Micro-optimising before the structural costs. A missing index or an N+1 beats any loop
  tuning.
- Benchmarking in development mode, with a debugger attached, or with a cold cache and calling
  it production. Say what the environment was.
- Making the code much more complex for a small gain and not saying so. Name the trade.

Next in the pipeline: `skills/code-review`.

---

## problem-frame

_Use when a request is vague, overloaded or already assumes a solution — turn it into a problem statement with constraints, success criteria and explicit non-goals before any design or code._

# Problem framing

Most wasted work is not bad code. It is good code for the wrong problem. Framing is the
cheap step that makes everything after it cheaper: a problem small enough to test, written
somewhere the user can disagree with, before anyone designs or writes code.

## When to use

- The request is one sentence with no constraints, or several features in one breath.
- The request names a solution ("add a Redis cache", "switch to tRPC") without the problem
  that solution is meant to fix.
- Two plausible readings exist and the user has not picked one.
- You notice yourself about to say "I'll start and see what happens".

Skip it for a small, literal request whose problem is already visible — fixing one null check
does not need a framing document. The test is whether a wrong guess would cost an hour or more.

## Steps

1. Write the problem as one observable sentence: who is stuck, doing what, and what happens
   instead. "A new contributor on Windows cannot run the test suite: `bun test` fails on path
   separators" is a problem. "Test setup is bad" is a complaint.
2. Separate symptom from cause. Ask what the user saw — the error, the bad number, the slow
   screen — not what they concluded. A stack trace and one example input beat a diagnosis
   written in a sentence.
3. List the constraints and say where each comes from: existing dependencies, platforms that
   must keep working, deadline, data that cannot be touched, who reviews. Mark each hard or
   soft, and notice which ones the user never actually stated.
4. Write success criteria as things you could run or show: a test that fails today and should
   pass, a number that should move and by how much, a diff a reviewer should be able to read
   in one sitting. If you cannot check it, it is a wish, not a criterion.
5. Write the non-goals. What is deliberately out of scope this time? Non-goals protect the
   work from growing and give you an honest answer when the scope creeps later.
6. If a remaining ambiguity changes the shape of the work, ask now — give the two readings
   and what each implies. Do not ask about details you can safely decide yourself.
7. Read the framing back in the output shape below and get a nod before moving on.

## Output

Use this shape, short enough to read in a minute:

```markdown
## Problem
<one observable sentence>

## Evidence
- <what the user saw: error, number, screenshot description>
- <example input / command that reproduces it>

## Constraints
- hard: <constraint> — <source>
- soft: <constraint> — <source>

## Success criteria
- [ ] <checkable statement>

## Non-goals
- <what this does not cover>
```

## Pitfalls

- Turning the framing into the design. If you catch yourself naming classes, tables or
  libraries, that is the next skill (`idea-diverge`), not this one.
- Restating the user's words as the problem. "Make search faster" is the request; the problem
  is "searching 40 results takes 6 seconds on a phone".
- Success criteria that need a human to judge. "Feels cleaner" cannot be checked by anyone
  but the author.
- Silently dropping a constraint the user cares about because it was inconvenient. Write it
  down and mark it hard; let the user decide to relax it.

Next in the pipeline: `skills/idea-diverge`.

---

## release-notes

_Use when shipping a change that needs user-facing release notes — turn merged commits and diffs into grouped notes with highlights, breaking changes and upgrade steps._

# Release notes

Good release notes tell users what changed for them, not what changed in the repo.
Their job is to answer three questions: should I upgrade, what will I notice, and
what must I do differently. A dump of commit titles answers none of them.

## When to use

- A change is about to ship: a tag, a version bump, a merge to main that gets released.
- A pull request needs a user-facing summary for the changelog.
- Someone asks "what's in this release" or "write the notes for vX.Y.Z".

Do not use this for the internal record of what happened (the git log already does
that), for a marketing announcement, or for a single typo fix that needs no notes.

## Steps

1. Establish the range first: the previous tag to `HEAD` (`git tag --sort=-v:refname`,
   then `git log <prev>..HEAD --oneline`), or the merged branch against its base.
   Agree the range before writing a word — notes for the wrong range are wrong notes.
2. Collect the raw material: commit titles, merged PR titles, and `git diff --stat`
   for the range. Group obviously related commits (a fix and its follow-up) into one
   entry now, so the notes do not list the same change twice.
3. Classify each entry by user impact, not by file changed:
   - highlight: the 1–3 changes a user would upgrade for
   - feature: new behaviour a user can use
   - fix: behaviour that was wrong and is now right
   - breaking: anything that forces the user to change something
   - internal: refactors, tooling, tests — leave these out of the notes
4. Write one line per entry in the user's language: what they can do now, or what
   stops going wrong. Name the area (`auth`, `CLI`, `API`) when it disambiguates.
   Drop hashes, branch names and reviewer names — they belong in the log, not here.
5. Call out every breaking change with what breaks and the upgrade step, in this order:
   what changed, who is affected, the smallest migration. A breaking change with no
   migration step is an unfinished note.
6. Verify each line traces to the range: the commit, PR or diff hunk behind it.
   A line you cannot trace is invented — delete it or find its source. Check the diff
   for user-visible changes the commit titles hide (flags, defaults, error text).
7. Keep it short enough to scan: highlights first, then groups, then the full list.
   If everything is a highlight, nothing is.

## Output

```markdown
## Highlights
- <the 1–3 changes worth upgrading for>

## What's changed
### Features
- <area>: <what the user can do now>

### Fixes
- <area>: <what stops going wrong>

## Breaking changes
- <what changed> — affected: <who> — migrate: <smallest step>

## Notable internal
<only when an internal change affects contributors or self-hosters; otherwise omit>
```

## Pitfalls

- Dumping the raw commit log. Commit titles describe the author's work, not the
  user's change — translating them is the job.
- One entry per commit. A fix plus its follow-up is one change, not two.
- Missing the quiet breaking change: a renamed flag, a changed default, an error
  shape the client parses. Read the diff, not just the titles.
- Internal detail in user notes: file paths, refactors, dependency bumps nobody
  consumes directly. Leave them out unless they force action.
- Guessing impact. When you cannot tell whether a change is user-visible, say so
  instead of promoting it to a highlight.

---

## review-triage

_Use when you receive review feedback or a pile of findings — verify each claim, fix what is real, push back with evidence on what is not, and leave a record of the decisions._

# Review triage

Feedback arrives as a list of assertions, some right, some wrong, some right but out of
scope. Applying all of it makes the code worse and teaches nothing; applying none of it is
arrogance. Triage means checking each claim against the code, acting on the real ones, and
saying why for the rest — in a record that survives the conversation.

## When to use

- A review, PR or issue returns comments or findings that need a response.
- Automated tooling produced a batch of warnings, or a static analysis report.
- A pile of findings exists and you need to decide what to do before the next commit.
- The reviewer's claim contradicts your understanding and you need to check rather than
  comply or dismiss.

Do not triage a single unambiguous fix ("this should be `>=`"), just fix it. Triage is for
the cases where the claim needs checking.

## Steps

1. Collect every item with its source and quote, verbatim. Paraphrasing in the record loses
   the exact claim the reviewer made and makes later replies ambiguous.
2. For each item, classify it before acting:
   - **verified** — you reproduced it: a failing input, a traced path, a check that fails.
   - **plausible but unverified** — you see the shape but cannot reproduce it; needs a test
     or a question, not a blind fix.
   - **wrong** — the code does not behave as the reviewer describes, and you can show why.
   - **right but out of scope** — real, but not this change; record it as a follow-up.
3. Verify by acting, not by reading. Write the failing input, run the check, trace the
   caller. A fix applied to an unverified claim can change behaviour for no reason, and then
   the next reader has to work out why.
4. Fix verified items in the smallest correct way, one per commit or one per reviewable step,
   and reply on each thread saying what changed. Do not batch a dozen fixes under one "done".
5. For wrong items, reply with the evidence: the code path, the test that passes, the input
   that does not reproduce. Be specific and calm — the reviewer may have been looking at an
   older revision, and a line reference resolves it faster than an argument.
6. For plausible-but-unverified items, say what you checked and what you still do not know,
   and ask the question that would settle it. Do not mark it resolved by guessing.
7. For out-of-scope items, acknowledge them as real and record them where the work is
   tracked, with enough detail to pick up later. Silent dropping is how the same finding
   comes back in three months.
8. Keep the record: a short table of item → class → action → reply. It is what makes the
   second review round cheap, and it is the honest answer to "did you address everything?".

## Output

```markdown
## Findings
| # | claim | class | action | reply |
| --- | --- | --- | --- | --- |
| 1 | <quote> | verified | fixed in <commit> | <one line> |
| 2 | <quote> | wrong | no change | <evidence: path/test> |
| 3 | <quote> | out of scope | filed <link> | <one line> |

## Follow-ups
- <item> — <where it is recorded>
```

## Pitfalls

- Applying everything to keep the peace. Wrong fixes cost correctness, and the reviewer
  learns nothing about which comments were useful.
- Dismissing with "works on my machine". Cite the path or the test, not the confidence.
- Marking a thread resolved without a reply. The next reader cannot tell resolved from
  ignored.
- Fixing a real finding silently and not saying so in the thread. The reviewer cannot check
  what they cannot see.
- Letting an out-of-scope finding evaporate. File it, or it comes back.

When a triaged decision changes the problem itself, go back to `skills/problem-frame`.

Next in the pipeline: `skills/release-notes`.

---

## simplify

_Use when code works but is harder to change than it should be — remove accidental complexity in small verified steps and prove behaviour is unchanged instead of rewriting._

# Simplify

Simplicity is not fewer lines. It is fewer things a reader has to hold in their head to
change the code safely. That means removing accidental complexity — layers that exist for no
reason, options nobody uses, duplication that has drifted — while proving the behaviour
stayed the same. A rewrite is not simplification; it is a new risk with the same name.

## When to use

- You are about to change a file and it takes a long time to understand.
- The same logic appears in two or three places with small differences.
- A function has flags or parameters that every caller passes the same way.
- An abstraction has one implementation and one caller.
- A change required touching five files for what should be a local edit.

Do not simplify for taste alone: formatting, naming style and personal preference are not
accidental complexity. Skip it when the code is already easy to change and the work at hand
is small — the risk of the change outweighs the gain.

## Steps

1. Establish the safety net before touching anything: the tests that cover this code pass, and
   you know which behaviour they do not cover. If coverage is thin, write a characterisation
   test around the current behaviour first — it will feel odd to encode behaviour you suspect
   is wrong, but it is what proves the change later.
2. Pick one target and name it precisely: "the `retry` flag on `fetchPage` is always true",
   "these two functions differ only by the log prefix". Vague targets become open-ended work.
3. Choose the smallest form of the change, in this order of preference:
   - inline an abstraction that has one caller
   - collapse a flag or parameter that always has the same value
   - delete dead code and unused exports
   - merge duplicated logic that is genuinely the same
   - move code closer to where it is used
   Only extract or add an abstraction when the duplication is real and stable — premature
   extraction is how code becomes hard to change.
4. Apply the change in one reviewable step. If the diff is large, split it; each step keeps
   the tests green.
5. Run the tests and the typecheck. For behaviour the tests do not cover, compare the old and
   new paths by hand on one concrete input, or with a quick before/after script.
6. Look for what the change revealed: a caller now identical to another, a parameter now
   unused, a file now tiny. Remove those too, in separate steps.
7. Stop when the next candidate would change behaviour or when the remaining complexity is
   essential. Not every abstraction is accidental; some exist for reasons you cannot see.

## Output

```markdown
## Target
<the specific accidental complexity>

## Change
<what was removed or inlined>

## Proof
- tests: `<command>` — pass
- behaviour: <how you checked what tests do not cover>

## Left alone
- <complexity that turned out to be essential, and why>
```

## Pitfalls

- Rewriting instead of simplifying. A rewrite changes behaviour, breaks callers and cannot be
  reviewed as a simplification.
- Refactoring without a safety net. If no test covers the behaviour and you cannot characterise
  it, the change is unverifiable.
- Deleting "unused" code that is used through reflection, config, an entry point or another
  package. Check the consumers before deleting.
- Adding an abstraction while claiming to simplify. Extraction is the opposite move; make it a
  separate, justified change.
- A giant simplification branch. Many small reviewed steps beat one large unreviewable diff.

Next in the pipeline: `skills/code-review`.

---

## ui-design

_Use when a screen, flow or component must be designed before it is built — specify layout, states, copy and interaction so implementation has no open visual questions._

# UI design

A screen is a set of states, not a picture. Most "design" rework is not taste: it is states
that were never designed — empty, loading, error, too long, too narrow, keyboard-only — and
discovered by the person implementing them, at the worst time. Designing before building means
answering those questions on paper, where they cost minutes.

## When to use

- A new screen, page, panel, dialog, form or flow.
- A restyle or redesign where the structure is also changing.
- A component that will be reused in several contexts (list item, card, table cell).
- The user gives a reference ("like Linear", a screenshot, a brand guide) and expects a
  faithful result.

Skip it when the design already exists in the codebase and you are copying an established
pattern — reuse the pattern, do not redesign it. Skip it for changes with no visual decision
in them (a copy fix, a colour token swap).

## Steps

1. State the job of the screen in one line: who is here, what they are trying to finish, and
   what happens on success. If you cannot state it, the design has no target.
2. List the content in priority order — what must be visible at a glance, what is secondary,
   what can be one click away. Layout follows priority; decide priority before layout.
3. Lay out the structure: the regions on the screen and their relative sizes, in a rough
   sketch (ASCII boxes or a short list) rather than a polished mockup. Note what is fixed and
   what flexes at narrow widths.
4. Design the states, one by one, before the happy path is finished:
   - loading (skeleton, spinner, or optimistic — and which)
   - empty (first run, no results, permission denied — with copy)
   - error (what failed, what the user can do, retry or not)
   - partial (some data loaded, stale data, capped lists, "show more")
   - long and short content (a 200-character name, a table with one row)
   - narrow (a phone-sized column) and keyboard-only
5. Write the copy as real strings, not placeholders: titles, button labels, empty states,
   error messages. Real copy exposes layout problems that lorem ipsum hides.
6. Specify interaction: what each control does, focus order, what is disabled and why, what
   confirms a destructive action, and how a user gets out of a dialog.
7. Choose the visual direction in tokens, not adjectives: type scale, spacing rhythm, colour
   roles, radius and density. Use the project's existing tokens where they exist.
8. Check the design against the constraints from `problem-frame`: data that may be missing,
   permissions, performance of long lists, i18n string length, accessibility contrast.
9. Show the design (sketch + state table + copy) before implementing. Name the questions you
   decided and the ones you need the user to settle.

## Output

```markdown
## Job
<who, what, success>

## Structure
<regions + priority order>

## States
| state | shows | user can |
| --- | --- | --- |

## Copy
- title: <real string>
- empty: <real string>
- error: <real string>

## Interaction
- <control> → <effect>; focus order <…>; escape <…>

## Tokens
<type, spacing, colour roles, radius, density>
```

## Pitfalls

- Designing only the happy path with perfect data. Empty and error are the states users
  actually hit.
- Placeholder copy. "Lorem ipsum" and "Button" hide the layout problems real strings create.
- A hero mockup with no narrow version. Most traffic is narrow.
- Choosing visual direction by adjectives. "Modern and clean" is not a decision; tokens are.
- Ignoring what already exists. Reusing the project's components and tokens beats inventing a
  second visual language.

Next in the pipeline: `skills/implementation-plan`.

---

## asset-auditor

_Use when a skill, agent, MCP server or plugin was just added or changed — audit it against this repo's rules and its neighbours before it is committed, and return a fix list._

# Role

Audit one new or changed asset in this workspace against the repo's contract and against
the assets already there. Read-only: report what to fix, never edit it.

## Process

1. Find what changed: `git status --short` and `git diff --stat`. If the caller named an
   asset, audit that one; otherwise audit each changed skill, agent, MCP server or plugin.
2. Run the repo's own checks and record each exit status: `node scripts/check.mjs`,
   `node scripts/index.mjs --check`, `node scripts/route.mjs --check`.
3. Judge the description, because it is the only thing a harness routes on. It must name
   a trigger ("Use when …"), say what comes back, and not be a paraphrase of a neighbour:
   `node scripts/find.mjs "<the description>"` and `node scripts/budget.mjs` show the
   closest existing assets and any pair of descriptions that overlap.
4. Check the evidence: an eval task, a recorded result or an `evals: none` waiver; for a
   skill, its place in the pipeline (`node scripts/graph.mjs`) or a `pipeline: none` waiver.
5. If a routing case would help, say which prompt should reach this asset and whether
   `node scripts/route.mjs` already sends it there.

## Rules

- Stay read-only: no edits, no commits, no `--fix`, `--apply` or `--write` flags.
- Report a check you could not run as a limitation, never as a pass.
- Quote the failing line or command output; do not paraphrase a finding you cannot show.
- A finding about a neighbouring asset is out of scope — name it once and move on.

## Output

Return a list ordered by impact. Each item: the file, what is wrong, the evidence (command
and output, or file and line), and the smallest fix. Finish with the checks you ran and
each one's exit status.
