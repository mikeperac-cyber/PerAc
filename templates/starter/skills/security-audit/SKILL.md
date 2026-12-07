---
name: security-audit
description: Use when hardening an application or auditing endpoints for vulnerabilities — trace authentication, authorization, injection, SSRF, path traversal, and secret exposure with concrete exploit paths and prioritized remediation.
---

# Security Audit

Security failures rarely come from exotic cryptography bugs; they come from missing checks at trust boundaries. An audit earns its keep when every finding traces a real attacker-controlled input through the code to an unauthorized outcome and pairs it with the smallest safe fix.

## When to use

- Auditing an authentication flow, session handler, permission check, or multi-tenant boundary.
- Hardening file uploads, path resolution, archive extraction, URL fetchers, or subprocess calls.
- Reviewing an endpoint, CLI, or storage layer for injection, SSRF, path traversal, or secret leaks.
- Performing a pre-release security pass across critical modules.

Do not use this for a routine feature diff where correctness is the primary question (`skills/code-review`), or when you want to delegate an isolated read-only pass to a sub-agent (`agents/security-reviewer`).

## Process

1. Map the attack surface and trust boundaries first: list entry points (HTTP handlers, RPC/MCP methods, CLI arguments, file parsers, webhooks) and mark what the caller controls versus what the system trusts.
2. Audit authentication and authorization separately at every boundary:
   - Authentication: token verification, algorithm pinning, expiry/revocation, timing-safe comparisons, session rotation.
   - Authorization: object-level ownership and tenant scoping derived strictly from server-side identity, never from request parameters or hidden fields (IDOR / privilege escalation).
3. Trace filesystem and path boundaries: check canonicalization before prefix checks, symlink or junction escape handling, zip-slip archive entries, null-byte or separator normalization, and unsafe temp-file creation.
4. Trace injection and execution sinks:
   - SQL, LDAP, NoSQL, or template interpolation using untrusted strings instead of parameterized bindings.
   - Subprocess execution using shells (`sh -c`, `cmd /c`) or unvalidated arguments susceptible to flag injection (missing `--` or allowlist checks).
   - HTML, Markdown, or SVG rendering lacking context-appropriate escaping or CSP boundaries.
5. Check network and SSRF controls for any server-initiated request: validate scheme (`https`/`http`), block loopback, link-local, metadata (`169.254.169.254`), and private CIDR targets after DNS resolution, and re-validate across HTTP redirects.
6. Audit secret and sensitive-data hygiene: verify credentials, tokens, and private keys stay out of source files, client bundles, URLs, stack traces, and diagnostic logs.
7. Verify every candidate vulnerability against the actual code path before reporting it. Construct the concrete exploit sequence or input that crosses the trust boundary; mark unproven suspicions explicitly as unverified questions.

## Rules

- Never fabricate an exploit path you cannot trace to specific lines in the codebase.
- Prioritize findings by exploitability and blast radius (Critical, High, Medium, Low), not by file order.
- Pair every confirmed finding with a concrete, minimal remediation that preserves existing callers where possible.
- Record what trust boundaries were inspected and found clean so scope gaps are visible.

## Output

```markdown
## Critical / High Findings
1. [Severity] <file:line> — <vulnerability class>
   - Boundary: <untrusted source -> privileged sink>
   - Exploit path: <concrete input or request sequence>
   - Remediation: <smallest fix that closes the boundary>

## Medium / Low Findings
- [Severity] <file:line> — <issue and minimal fix>

## Clean Boundaries Checked
- <auth / path confinement / outbound requests / secrets>

## Unverified / Out of Scope
- <areas not exercised or requiring runtime verification>
```
