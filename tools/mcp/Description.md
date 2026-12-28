---
name: mcp
output:
  servers: list
  tools: list
  data: object
  text: string
active: True
require_permissions: True
backgroundable: False
---
Calls tools on the MCP servers registered on this machine. An MCP server is a separate program with
its own tools, such as the Spotify app, a database or a company's API.

First `load` a server to get its tools and their argument schemas. Then `call` one of those tools. A
loaded server keeps running, so load it once per conversation.

- `list` shows every registered server, whether it is loaded, and the file it is registered in.
- `load` starts `server` and returns its tools, with descriptions and input schemas.
- `call` runs `tool` on `server`. Name the `arguments` exactly as the schema does.
- `stop` shuts a server down. They also stop when the app exits.

When a tool fails, the error is the server's own explanation, such as "Spotify is not running". Act on
it before you try again.

The user registers servers in ~/.cuacode/mcp/servers.json, and they run with the user's privileges. Use
only the names that `list` returns.
