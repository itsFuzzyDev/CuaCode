---
name: look
output:
  app: str
  window: str
  elements: str
  picture: image
  notes: str
active: True
require_permissions: False
platforms: [darwin]
---
Looks at one app's window without touching it: a picture of that window alone, and a
numbered list of what is in it. The window can be behind others. The person sees no
change.

Use the numbers in `act`: `[12] button "Save"` is `{"click": 12}`. They belong to the last
look at that window, and act and app_open return a fresh look, so look again only when
something may have changed by itself.

Not every app says what is in its window. When one does not, the words are read off the
picture and numbered too, as `[14] text "Start"`, and they work the same in a step. Icons
and drawings have no number then: use their place.

The picture is of the window, and a place in it is [x, y] from the window's top left
corner. Use a place for what has no number, such as a canvas or a map. For something
small, pass zoom=[x, y, width, height] to see that part larger. Places in steps are always
those of the whole window, not of the zoomed picture.

With no app it shows the whole screen and names every window. That is for finding out what
is there. Nothing can be clicked from it.
