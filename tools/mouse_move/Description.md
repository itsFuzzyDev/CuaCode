---
name: mouse_move
output:
  moved_to: [int, int]
active: True
needs_sight: True
require_permissions: False
platforms: [windows, linux]
---
Moves the mouse to a screen coordinate (x, y) without clicking. Read the coordinate off the grid in the
latest screenshot, in logical pixels.
