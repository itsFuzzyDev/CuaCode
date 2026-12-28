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
Does a list of steps in one app's window and returns a new look at it. The app stays behind the
person's windows, and they keep their own mouse and keyboard.

Put every step you can already plan in one call. Filling in a form and sending it is one call. End
the list where you have to see the result before you can choose the next step.

A step is an object with one of these keys:
- {"click": 12} clicks an element by its number. {"click": [x, y]} clicks a place in the window. Add
  "count": 2 for a double click, "button": "right", or "holding": ["shift"].
- {"text": "Hello Sam", "into": 7} clicks the field and types Hello Sam. Without "into" it types
  where the keyboard focus is. Add "replace": true to clear the field first. A new line in the text
  presses return.
- {"key": "cmd+s"} presses a key or a shortcut. Add "count" to repeat it.
- {"menu": "File > Export"} picks an item from the app's menu bar. It works more often than a
  shortcut.
- {"scroll": [0, 400]} scrolls right and down in pixels. Add "at" with an element or a place.
  {"scroll": 30} scrolls until element 30 is in view.
- {"drag": [[x, y], [x, y]]} drags from the first to the second. Each can also be a number.
- {"until": "Results"} waits until those words are in the window. {"until_gone": "Loading"} waits
  until they are gone. Both wait up to ten seconds, or as long as "seconds" says. Use one after
  anything that loads. {"wait": 300} waits that many milliseconds, for when no words show that it is
  ready.

Every number in the list refers to the last look at this window. `did` says which steps were done.
If a step fails or a new window opens, the call stops there and `stopped` says why.
