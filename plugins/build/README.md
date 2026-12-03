# Plugin: build

The ten software-building skills as one bundle, in pipeline order. Load it when a project
needs the whole flow rather than one step; link a single skill when only that step applies.

| Step | Asset | Purpose |
| ---- | ----- | ------- |
| 1 | `skills/problem-frame` | Turn a vague request into a problem with constraints and non-goals |
| 2 | `skills/idea-diverge` | Generate genuinely different approaches and score them |
| 3 | `skills/experiment-branch` | Try the unclear approaches in parallel and keep the winner |
| 4 | `skills/design-contract` | Pin the API, data shapes and error behaviour |
| 4 | `skills/ui-design` | Pin layout, states, copy and interaction |
| 5 | `skills/implementation-plan` | Order the work with the first concrete step |
| 6 | `skills/perf-profile` | Measure before and after a speedup claim |
| 6 | `skills/simplify` | Remove accidental complexity in verified steps |
| 7 | `skills/code-review` | Find correctness, security and design problems in a diff |
| 8 | `skills/review-triage` | Verify review feedback, fix what is real, push back on the rest |

## Install

```bash
node scripts/link.mjs --profile build --apply
```

Harnesses list this bundle for `claude` and `codex`; a harness that is not listed there is
skipped by `link.mjs` and reported by `doctor.mjs`.

## Related

- `profiles/build.json` — the same set as a profile, for linking without the plugin.
- `skills/librarian` — routes to one asset when a whole pipeline is overkill.
