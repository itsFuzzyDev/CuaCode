---
name: show
output:
  app: str
  window: str
  showing: list
  clicked: str
  stopped: str
  elements: str
  picture: image
  notes: str
  person: str
active: True
require_permissions: False
platforms: [darwin]
---
Draws on the person's screen, over an app's window, to show them something. Clicks go through the
drawings, and nothing happens in the app.

Use it when they want to see or learn something themselves, or ask about what is in front of them. When
they want it done, use `act`.

A mark is an object with one of these keys. Any of them can have a "note", a few words shown beside it:
- {"circle": 12, "note": "Exports the file"} circles an element of the last look. It also takes [x, y],
  or [x, y, width, height] for a part of the window.
- {"arrow": [[x, y], 12]} points from the first to the second. Each is a number or [x, y].
- {"line": [[x, y], [x, y], ...]} draws through those places.
- {"note": "Your layers are here", "at": 12} shows words by themselves. Without "at" they are at the
  bottom of the window.

Numbers and places come from the last look at that window, so look at it first. Marks move with what
they are on, and they stay after your reply. A circle or an arrow on something small, such as a button,
goes away once the person clicks it. Pass clear=true to remove the earlier marks first.

To take somebody through steps, pass wait=60. The call then waits until they click what you marked and
returns a new look, so that you can show the next step. If all the steps are already in the window, pass
them together with in_turn=true. Each one appears after the one before it was clicked.

Without `app` you can pass one note, which appears on a card. Use that for a short answer when the
person is in another app. It is not shown when they are at the chat.
