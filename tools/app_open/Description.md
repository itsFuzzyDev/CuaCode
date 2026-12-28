---
name: app_open
output:
  ok: bool
  app: str
  snapped: bool
  self_snapped: bool
active: True
require_permissions: False
---
Opens an app by name, or by path on macOS, and waits up to 5 seconds for its window. It then puts your
own window, the terminal this agent runs in, on the left 30% of the screen and the app on the right
70%.

If you know the app's name, use this instead of the dock, taskbar or launcher.
