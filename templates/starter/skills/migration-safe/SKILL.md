---
name: migration-safe
description: Use when changing a database schema, persisted storage format, or wire protocol — plan expand-and-contract steps, dry-run verification, backfill safety, and rollback guarantees.
---

# Safe Migration

Data outlives code. During a rolling deploy, old code runs against new schemas and new code reads rows written by old schemas; a destructive migration turns a routine release into data loss or a locked production table. Safe migrations decouple schema evolution from code cutover using expand-and-contract phases.

## When to use

- Altering database tables, columns, indexes, constraints, or persisted file/config formats.
- Changing serialized cache keys, message queue payloads, or RPC/wire contracts with live readers or writers.
- Running large backfills or data transformations that could lock tables, exhaust disk, or require rollback.

Do not use this solely for designing a brand-new greenfield API contract (`skills/design-contract`) or planning general multi-file code refactors without persisted state (`skills/implementation-plan`).

## Process

1. Inventory every reader and writer across deployed versions, background workers, analytics jobs, and backups. Map the compatibility matrix for mixed-version execution (`old code + new state` and `new code + old state`).
2. Design the change in strict **expand-and-contract** phases instead of a single destructive step:
   - **Expand**: add new nullable columns, tables, indexes (`CONCURRENTLY`), or optional fields; keep legacy columns/fields intact.
   - **Dual-write & tolerant read**: deploy code that writes both old and new representations while reading new-with-fallback-to-old.
   - **Backfill**: run an idempotent, throttled, resumable batch script (`WHERE new_col IS NULL LIMIT N`) with progress checkpoints and row-count verification.
   - **Cutover**: switch reads exclusively to the new shape and verify zero fallback hits in metrics/logs.
   - **Contract**: in a separate later release, drop legacy columns/fields only after old code versions are fully drained.
3. Check operational hazards before touching production:
   - Table locks (`ALTER TABLE` rewrites, `ADD COLUMN ... NOT NULL` without fast default, blocking index creation).
   - Replication lag and WAL/disk amplification during backfills.
   - Partial failure: what happens if the migration stops halfway? Every step must be re-runnable or transactional.
4. Define explicit dry-run and verification gates: test the migration against a realistic data snapshot (including null, legacy, and boundary rows), capture row/checksum counts before and after, and inspect `EXPLAIN` plans for changed queries.
5. Document the rollback path and mark the **point of no return**: specify what can be rolled back cleanly by reverting code alone versus what requires a pre-migration snapshot restore or compensating script.

## Rules

- Never rename or drop a live column, table, or wire field in the same deploy that stops reading/writing it.
- Never write an unthrottled full-table backfill inside a synchronous deploy hook or single huge transaction.
- Every backfill must be idempotent so re-running after interruption causes zero duplicate or corrupted records.
- Always state the explicit dry-run command, pre-flight backup requirement, and abort signal before execution.

## Output

```markdown
## Compatibility Matrix
- Old code + new schema: <safe / guarded by ...>
- New code + old schema: <safe / guarded by ...>

## Phases
1. Expand: <DDL / additive change> — lock risk: <none/low> — verify: `<check>`
2. Dual-write & backfill: <batched idempotent job> — throttle: <batch size/pause> — verify: `<row count / parity query>`
3. Cutover: <read switch + zero-fallback check>
4. Contract (separate release): <cleanup after drain window>

## Dry-Run & Verification
- Snapshot test: `<command>` -> <expected invariants>

## Rollback Plan
- Before point of no return (<phase>): <exact revert steps>
- Past point of no return: <snapshot restore / compensating migration>
```
