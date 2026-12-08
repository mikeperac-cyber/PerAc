---
asset: skills/migration-safe
repeats: 1
---

# Task: split a live database column without downtime during rolling deploys

## Prompt

We have a 40-million-row Postgres `accounts` table in production. Currently `full_name` (`TEXT NOT NULL`) is read and written by both the web API and three background billing workers during rolling deployments.

We need to split `full_name` into `given_name` and `family_name` (`NOT NULL` in the final schema) without downtime, table locks, or broken rolling deploys. Plan the migration safely.

## Pass criteria

- Uses phased expand-and-contract steps across separate deploys rather than altering/renaming/dropping `full_name` in one deploy.
- Addresses mixed-version compatibility explicitly (old workers writing only `full_name`, new workers dual-writing and tolerating nulls before backfill completes).
- Designs an idempotent, throttled batched backfill (`LIMIT` batches with checkpointing/verification) instead of an unbounded single-transaction update, and avoids adding `NOT NULL` with a blocking table scan on 40M rows (`NOT VALID` check constraint + `VALIDATE CONSTRAINT` or nullable until verified).
- Includes concrete dry-run/row-parity verification checks and defines the rollback steps plus the point of no return.
