---
name: describe_image
output:
  description: str
  text: str
  provider: str
active: True
require_permissions: False
blind_only: True
---
Answers a question about an image. You cannot see images, so this tool captures the image, shows it to
a model that can, and returns that model's answer as text.

It takes the screenshot itself. Pass source "screen" for the current screen, or a file path or image
URL.

Ask one specific question. "What does the error dialog say" gets you the text. "Describe the screen"
mostly gets you things you do not need. The answer leaves out what you did not ask about. The `text`
field holds the exact words from the image, so use it for error messages, values and labels.

Each call is an extra model run. Coordinates in the answer are guesses, so do not click on them.

{using_apps}
