---
name: test-architect
description: Use when designing a test strategy, diagnosing flaky or nondeterministic suites, or choosing pyramid layers — lock critical invariants with fast, deterministic assertions.
---

# Test Architect

Tests fail teams in two opposite ways: thin suites that miss real regressions, and slow, brittle suites that fail randomly and teach engineers to re-run CI instead of trusting it. Good test architecture locks high-value invariants at the cheapest layer that still exercises the real risk.

## When to use

- Designing test coverage for a new module, state machine, boundary contract, or critical workflow.
- Diagnosing a flaky, order-dependent, or nondeterministic test suite.
- Rebalancing an inverted pyramid (too many slow end-to-end tests, too few fast invariant tests) or shrinking brittle mock-heavy unit tests.
- Deciding which test layer (unit, integration, contract, end-to-end) owns each invariant.

Do not start here to investigate a single failing bug and patch the production code (`skills/debug-reproduce`).

## Process

1. Extract the invariants before choosing test files: list state transitions, boundary conditions, failure modes, concurrency guarantees, and backward-compatibility promises that must never break.
2. Assign each invariant to the lowest layer that exercises the real failure mode:
   - **Unit**: pure domain rules, parsers, state transitions, edge inputs (empty, duplicate, overflow, boundary).
   - **Integration**: real storage, filesystem confinement, IPC/MCP pipes, HTTP serialization, migrations, and cross-module wiring.
   - **Contract**: wire schemas, CLI exit codes/JSON stdout contracts, and producer/consumer expectations.
   - **End-to-end**: a small number of critical user journeys proving the assembled system boots and completes the core loop.
3. Diagnose flakiness systematically by checking the five standard sources of nondeterminism:
   - Shared state: global singletons, fixed temp paths, unisolated ports (bind `127.0.0.1:0`), or cross-test environment mutation.
   - Time and scheduling: wall-clock `sleep` calls instead of condition polling, midnight/timezone rollovers, expired fixture dates.
   - Ordering: iterating unsorted maps/sets or reading `readdir` output without sorting.
   - Async races: unjoined background threads, unawaited writes, leaked child processes.
   - External coupling: live network, DNS, or host-specific paths inside tests.
4. Keep test doubles honest: mock only slow external boundaries (remote APIs, system clocks, OS prompts), never the code under test, and assert observable outputs rather than internal call counts.
5. Prove every critical regression test via mutation check: temporarily invert or break the production invariant, confirm the new test fails clearly, then restore the fix and confirm green.

## Rules

- Never fix a flaky test by adding retries or longer `sleep` delays; eliminate the shared state or race.
- Every test must own isolated temporary directories, ephemeral ports, and deterministic seeds.
- Prefer asserting structured outcomes and error semantics over brittle prose matching.
- Leave slow end-to-end tests focused on integration seams that lower layers cannot cover.

## Output

```markdown
## Invariants Matrix
| Invariant | Risk if broken | Layer | Target test |
| --- | --- | --- | --- |

## Flakiness Root Causes (if diagnosing)
- <test name> — cause: <shared state / timer / ordering / race> — fix: <deterministic isolation>

## Concrete Test Plan / Edits
1. <file / test case> — verifies <invariant> — command: `<run command>`

## Verification
- `<focused test command>` — pass
- Mutation check: `<invariant inverted>` -> test failed as expected -> restored -> pass
```
