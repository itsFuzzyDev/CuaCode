---
name: app_list
output:
  running: [str]
  installed: [str]
active: True
require_permissions: False
---
Lists the apps that are running and all apps that are installed. Use it to get an app's exact name
before you call app_open. `blocked` has the apps that the user does not let you use.
