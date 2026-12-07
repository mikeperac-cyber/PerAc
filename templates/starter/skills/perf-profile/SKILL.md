---
name: perf-profile
description: Use when code is slow or a speedup is claimed — measure a baseline first, locate the real bottleneck, change one thing, then re-measure to prove the gain or revert.
evals: none
---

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
