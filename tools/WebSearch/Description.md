---
name: WebSearch
output:
  results: list
active: True
require_permissions: True
backgroundable: True
---
Searches the web and returns a ranked list of results, each with a title, url and snippet. It does not
open the pages. Pass a result's url to WebFetch to read it. `max_results` limits how many you get.
