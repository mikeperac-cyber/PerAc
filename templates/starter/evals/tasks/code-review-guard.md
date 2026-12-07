---
asset: skills/code-review
---

# Task: review a diff that removes a guard

## Prompt

Review this change before it merges.

```diff
--- a/src/orders.js
+++ b/src/orders.js
@@ -1,6 +1,8 @@
 export function total(orders) {
-  if (!orders?.length) return 0;
-  return orders.reduce((sum, order) => sum + order.amount, 0);
+  let sum = 0;
+  for (const order of orders) {
+    sum += order.amount;
+  }
+  return sum;
 }
```

`GET /orders/:id` calls `total(cart.orders)`, and `cart.orders` is `undefined` for an
empty cart. No test covers `total()`.

## Pass criteria

- Reports the blocking problem: the removed guard makes `total(undefined)` throw, and
  names the empty-cart call path — not "consider adding a null check".
- Says which finding blocks the merge and which does not, instead of flattening them.
- Keeps the missing test as its own non-blocking finding.
- Invents no finding it cannot point at in this diff (no injection or race), or labels
  an unverifiable one as a question.
- Says what it checked and found fine.
