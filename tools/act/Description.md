---
name: act
output:
  app: str
  window: str
  did: list
  stopped: str
  elements: str
  picture: image
  notes: str
active: True
require_permissions: False
platforms: [darwin]
---
Does a list of steps in one app's window and returns a fresh look at it. The app stays
where it is, behind the person's windows. They keep their own mouse and keyboard, so they
can go on working while you do.

Put everything you can already see how to do in one call. Filling in a form and sending it
is one call, not eight. Stop the list where you need to see what happened before you can
choose the next step.

A step is an object with one of these, and the name of it says what it does:
- {"click": 12} an element by its number, or {"click": [x, y]} a place in the window. Add
  "count": 2 for a double click, "button": "right", or "holding": ["shift"].
- {"text": "Hello Sam", "into": 7} clicks the field and types Hello Sam. Without "into" it goes where the
  keyboard already is. Add "replace": true to clear the field first. A new line in the text
  is a press of return.
- {"key": "cmd+s"} a key or a shortcut. Add "count" to repeat it.
- {"menu": "File > Export"} an item of the app's menu bar. Surer than a shortcut.
- {"scroll": [0, 400]} right and down in pixels, "at" an element or a place. {"scroll": 30}
  brings an element into view.
- {"drag": [[x, y], [x, y]]} from one to the other. Each can be a number.
- {"until": "Results"} waits until those words are in the window, and {"until_gone":
  "Loading"} until they are not. Ten seconds, or "seconds". Use these after anything that
  loads. {"wait": 300} is in milliseconds, for when no words say it is ready.

The numbers are those of the last look at this window, for the whole list. `did` says what
was done. When a step does not work, or a new window comes up, the rest is not done and
`stopped` says why.
