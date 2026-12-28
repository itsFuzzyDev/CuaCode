---
name: WebFetch
output:
  website: str
  output: str | object
  truncated: bool
active: True
require_permissions: True
backgroundable: True
---
Fetches one web page and returns its content. Pass a full URL (https://...). It cannot open pages behind
a login or a paywall.

A fetch costs more than a search, so choose the page from WebSearch snippets, and read one result before
you fetch the next.

digest is the default mode. A subagent reads the page for your goal, and you get {answer, found, quotes,
next_urls}. found is false when the page does not answer the goal. quotes are exact text from the page.
next_urls are links that may answer it better.

full returns the page as markdown, without navigation, ads and scripts. Images become [image: alt text].
Use it when you need the exact text, such as code, config or numbers. A long page is cut off with a note.
Use digest for those.
