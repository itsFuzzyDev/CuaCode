---
name: click
output:
  clicked_at: [int, int]
  button: str
  clicks: int
active: True
needs_sight: True
require_permissions: False
platforms: [windows, linux]
---
Clicks at a screen coordinate (x, y). Read the coordinate off the grid in the latest screenshot, in
logical pixels. Set clicks to 2 for a double-click.
