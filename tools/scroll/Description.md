---
name: scroll
output:
  scrolled_at: [int, int]
  dx: int
  dy: int
active: True
needs_sight: True
require_permissions: False
platforms: [windows, linux]
---
Scrolls at a position (x, y). Positive dy scrolls down and positive dx scrolls right.

The distance differs per app and does not match pixels. Scroll in small steps, such as dy=100-200, and
take a screenshot after each.
