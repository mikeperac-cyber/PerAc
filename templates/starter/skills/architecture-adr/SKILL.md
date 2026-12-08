---
name: architecture-adr
description: Use when capturing an irreversible technical decision — document context, evaluated alternatives, chosen architecture, trade-offs, and consequences in a concise ADR.
evals: none
---

# Architecture Decision Record

Teams repeatedly re-litigate past technical choices because the code shows what was built, never why the alternatives were rejected. An Architecture Decision Record (ADR) preserves the constraints, trade-offs, and assumptions at the moment of commitment so future engineers know both why a boundary exists and what change would invalidate it.

## When to use

- Committing to an irreversible or high-cost structural decision: storage engine, wire protocol, auth model, deployment topology, core runtime dependency, or cross-service boundary.
- Resolving an architectural fork after exploring options (`skills/idea-diverge` or `skills/experiment-branch`).
- Recording why an unconventional constraint or intentional non-goal exists so later contributors do not accidentally undo it.

Skip this for local refactors, easily reversible library swaps, or API field shapes already covered by `skills/design-contract`.

## Process

1. Confirm the decision crosses the cost-of-reversal threshold: if changing your mind in three months takes less than half a day, a code comment or PR note is enough; write an ADR only for sticky choices.
2. State the context and forcing constraints in 3–5 concrete sentences: scale/latency numbers, compliance or platform limits, team ownership, and what happens if no decision is made.
3. Document at least two genuinely viable alternatives (including "do nothing / keep current approach" when plausible). List concrete pros and cons tied directly to the stated constraints — never invent strawman options just to flatter the winner.
4. State the decision unambiguously in active voice: what system boundary is adopted, what is explicitly out of scope, and who owns the boundary.
5. Record the consequences honestly:
   - Positive outcomes unlocked now.
   - New operational costs, complexity, migration burden, or failure modes accepted.
   - Revisit triggers: specific measurable conditions (traffic threshold, latency ceiling, EOL date) under which the team should supersede this ADR.
6. Save the ADR alongside existing project records (e.g., `docs/adr/NNNN-<slug>.md` or `docs/decisions/`) and link any related `skills/design-contract` specs.

## Rules

- Keep the entire ADR readable in under three minutes — cut background history that does not constrain the choice.
- Never hide downsides of the chosen option; unstated trade-offs surprise operators in production.
- Mark superseded ADRs as `Superseded by <ref>` rather than rewriting history.
- Distinguish verified constraints (measured numbers, hard requirements) from assumptions.

## Output

```markdown
# ADR-NNNN: <Short Decision Title>

- Status: Proposed | Accepted | Superseded by <ref>
- Date: YYYY-MM-DD
- Owners: <team or role>

## Context
<3-5 sentences on the problem, hard constraints, and forcing forces>

## Options Considered
1. **<Option A>** — pros: <...> — cons: <...>
2. **<Option B>** — pros: <...> — cons: <...>

## Decision
<Clear active-voice choice and scope boundary>

## Consequences
- Gains: <...>
- Costs & Risks: <...>
- Revisit when: <observable trigger>
```
