# Quality Guard Plugin Bundle

Verification, security, and reliability bundle pairing pre-merge code review, vulnerability auditing, deterministic test architecture, reproduction-first debugging, finding triage, and an adversarial read-only security reviewer agent.

## Included Assets

- `skills/code-review`
- `skills/security-audit`
- `skills/test-architect`
- `skills/debug-reproduce`
- `skills/review-triage`
- `agents/security-reviewer.md`

## Usage

```bash
perac sync --plugin quality-guard          # dry-run preview
perac sync --plugin quality-guard --apply  # sync into supported harnesses
```
