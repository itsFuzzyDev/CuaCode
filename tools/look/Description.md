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
Shows one app's window without touching it. You get a picture of that window and a numbered list of
what is in it. The window can be behind others, and the person sees no change.

Use the numbers in `act`: `[12] button "Save"` is `{"click": 12}`. They belong to the last look at that
window. act and app_open return a new look themselves, so look again only when something may have
changed on its own.

Some apps do not say what is in their window. The words are then read off the picture and numbered, as
in `[14] text "Start"`, and you use them the same way. Icons and drawings have no number then.

For something without a number, such as a canvas or a map, use its place [x, y], counted from the
window's top left corner. To see something small, pass zoom=[x, y, width, height]. Places in steps are
always in the whole window and never in the zoomed picture.

Without `app` you get the whole screen and the name of every window. You cannot click from that.
