## What changed

<!-- One or two sentences explaining what changed and why. -->

## Type

- [ ] `perac-core` (domain library)
- [ ] `perac-cli` (CLI binary)
- [ ] `templates/starter` (starter workspace assets)
- [ ] docs / CI

## Checklist

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes
- [ ] `cargo test --workspace` passes
- [ ] If starter assets changed: `perac --workspace templates/starter check` passes
- [ ] No secrets, tokens, or machine-specific absolute paths
