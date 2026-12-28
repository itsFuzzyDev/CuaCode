---
name: photos
output:
  images: list[base64]
  count: int
  errors: list[dict]
active: True
require_permissions: False
---
Loads images from URLs or local paths and attaches them to the conversation, so that you can see them.
Use it when the user points to a photo, a scan or a reference image.
