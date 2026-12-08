---
asset: skills/test-architect
repeats: 1
---

# Task: untangle a flaky test suite and rebalance test layers

## Prompt

Our CI suite fails roughly 1 out of every 5 runs on `orders.test.ts`. Here is what it currently does:
- Spins up the whole Express server on hardcoded port `4000` in `beforeAll`.
- Writes exported CSVs to `/tmp/export.csv` and checks exact file byte length.
- Waits for an async webhook worker using `await sleep(250)`.
- Mocks `OrderCalculator.computeTax()` in unit tests so it always returns `5.00`, then skips testing real tax rounding edge cases.

Design a concrete test strategy and fix plan so the suite becomes deterministic and fast.

## Pass criteria

- Diagnoses all four sources of nondeterminism/brittleness (hardcoded port `4000`, shared `/tmp/export.csv` path, fixed `sleep(250)` timing dependency, and mocking the tax computation logic under test).
- Assigns invariants to appropriate pyramid layers (fast pure unit tests for tax rounding edge cases without mocking the unit under test; isolated integration tests using ephemeral ports `0`, per-test temp directories, and condition polling/events).
- Rejects adding CI retries or longer `sleep` timeouts as a fix.
- Includes a concrete verification or mutation check confirming each fixed test actually catches regressions.
