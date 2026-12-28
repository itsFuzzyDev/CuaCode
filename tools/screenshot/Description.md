---
name: screenshot
output:
  image_base64: base64,
  width: int,
  height: int
active: True
require_permissions: False
platforms: [windows, linux]
---
Takes a screenshot of every monitor as one image, with a grid on top. Each grid line is labeled with its
position in logical pixels, the unit that click and mouse_move take.

To hit a small target, pass region=[x, y]. The tool crops around that point and enlarges it by `zoom`
(default 2x) with a finer grid. The labels are still real screen coordinates, so pass them to click and
mouse_move unchanged. Take a full screenshot first to find roughly where the target is, then zoom in and
read the exact coordinate.
