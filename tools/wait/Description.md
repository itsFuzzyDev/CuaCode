---
name: wait
output:
  waited: number
active: True
require_permissions: False
platforms: [windows, linux]
---
Waits the given number of seconds, up to 10, for something on screen to finish. Most apps and pages are
ready by the time your next call runs, so take a screenshot first and wait only if it is still loading.
