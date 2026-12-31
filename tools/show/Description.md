---
name: show
output:
  app: str
  window: str
  showing: list
  failed: list
  next: str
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
Draws on the person's screen to show or explain something. With `app` it draws over that app's window.
Clicks go through the drawing, and nothing happens in the app. Without `app` it draws on a board, an
empty panel of its own.

Use it when they want to see or learn something themselves, or ask about what is in front of them. When
they want it done, use `act`.

A mark is an object with one of these keys:
- {"circle": 12} goes around element 12 of the last look. It also takes [x, y], or
  [x, y, width, height] for a part of the window. So do box, highlight and underline.
- {"box": [x, y, width, height], "label": "Worker"} is a rectangle. The label is inside it.
- {"highlight": 12} and {"underline": 12} are for words they should read.
- {"arrow": [[x, y], 12]} points from the first to the second. Each is a number or [x, y].
- {"line": [[x, y], [x, y], ...]} goes through those places. Sharp turns stay sharp. End where it began
  to close the shape.
- {"note": "Your layers are here", "at": 12} is words by themselves, beside element 12. With
  "at": [x, y] they are centered there. Without "at" they are at the bottom.

Any mark can also have:
- "note": a few words beside it. A free place is found for them.
- "color": blue, purple, pink, orange, green, red or yellow. Use one color for one meaning, such as red
  for what is broken.
- "fill": true to fill the shape.

## On a window

Numbers and places come from the last look at that window, so look at it first. Marks move with what
they are on, and they stay after your reply. A circle, a box or an arrow on something small, such as a
button, goes away once the person clicks it.

## On the board

Leave out `app` to explain something that is in no window, such as why a bug happens or how parts fit
together. The board is 900 wide and 560 high, and [0, 0] is its top left corner. Draw a box with a label
for each part. Then connect them by label: {"arrow": ["Worker", "Helper"], "note": "sends the marks"}.
Leave 120 or more between boxes when the arrow has a note. Three to seven boxes are enough.

One note and nothing else, without `app`, goes on a small card. Use that for a short answer when the
person is in another app. It is not shown when they are at the chat.

## Check it before you reply

The result has a picture of the window or the board with your drawing on it. Look at it every time.
- `failed` lists the marks that were not drawn and why. The others are on the screen. Correct the ones
  in `failed` and send only those.
- After an error, nothing new was drawn. Do what the error says and call show again.
- If a mark is on the wrong thing, or words cover something that matters, draw it all again with
  clear=true.
- If `notes` says the person cannot see the drawing yet, begin your reply with what they have to do to
  see it.

Do not leave a drawing that is wrong or half done, and do not say that you drew something that is not in
the picture. If it fails twice for the same reason, clear it, explain in words and say that the drawing
did not work.

## Steps

To take somebody through steps in an app, pass wait=60. The call then waits until they click what you
marked and returns a new look, so that you can show the next step. If all the steps are already in the
window, pass them together with in_turn=true. Each one appears after the one before it was clicked.

Up to 40 marks can be up at once. Pass clear=true to remove the earlier ones first.
