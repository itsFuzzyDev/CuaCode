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
Draws on the person's screen, over an app's window, to show them something: where to click, what
you mean, how things belong together. Clicks go through the drawings. It does nothing in the app.

It is for when they want to see or learn something themselves, or ask about what is in front of
them. When they want it done, do it with `act`.

A mark is an object with one of these. Any of them can have a "note", a few plain words beside it:
- {"circle": 12, "note": "Exports the file"} around an element of the last look, or around
  [x, y], or around the part [x, y, width, height].
- {"arrow": [[x, y], 12]} from one to the other. Each is a number or [x, y].
- {"line": [[x, y], [x, y], ...]} through all of these places, for anything else you draw.
- {"note": "Your layers are here", "at": 12} words by themselves. Without "at" they are at the
  bottom of the window.

Numbers and places are those of the last look at that window, so look at it first. Marks stay
with what they are on when the window moves or scrolls, and they stay after your reply. A circle or
an arrow on something small, such as a button, is gone once the person has clicked that. Pass clear=true to take the earlier ones away
first, when they are no longer about the same thing.

To take somebody through steps, pass wait=60. The call then lasts until they have clicked what is
circled or pointed at, and returns a fresh look, so that you can show the next step. Give several steps at once with
in_turn=true when all of them are in the window already: each comes up when the one before it was
clicked.

Without `app` it takes one note, which comes up on a card for somebody who is in another app and
does not see the chat. Use that for a short answer. When they are at the chat it is not shown.
