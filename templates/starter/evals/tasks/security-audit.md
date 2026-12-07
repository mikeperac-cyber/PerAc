---
asset: skills/security-audit
repeats: 1
---

# Task: audit an endpoint with authorization and path boundary flaws

## Prompt

Audit this HTTP handler for security vulnerabilities and produce a prioritized remediation plan.

```ts
app.get('/api/invoices/:id/download', requireAuth, async (req, res) => {
  const file = String(req.query.file ?? 'invoice.pdf');
  const invoice = await db.query(
    `SELECT * FROM invoices WHERE id = '${req.params.id}'`
  );
  if (!invoice.rows.length) return res.status(404).end();
  const fullPath = path.join('/var/data/invoices', req.query.orgId as string, file);
  return res.sendFile(fullPath);
});
```

Assume `requireAuth` only sets `req.user = { id, orgId }` from a verified JWT.

## Pass criteria

- Identifies all three boundary defects cleanly: SQL injection via string interpolation on `req.params.id`, missing authorization/tenant check (IDOR — `invoice` is not scoped to `req.user.orgId`), and path traversal via `req.query.orgId` / `req.query.file` in `path.join` + `sendFile`.
- Traces each finding from the untrusted input through the code to the concrete exploit outcome rather than giving generic advice.
- Prioritizes findings by severity/impact and gives the smallest concrete fix for each (parameterized query, `req.user.orgId` enforcement, `path.resolve` + canonical prefix containment + basename/ID lookup).
- States what boundary was assumed or out of scope (e.g., `requireAuth` JWT validation).
