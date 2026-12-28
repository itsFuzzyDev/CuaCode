---
name: adding-mcp-servers
description: Register or write an MCP server, so that CuaCode can use a desktop app, a database or another program it has no tool for. Use when the user wants to add an MCP, asks why an MCP is not showing up, or asks what MCP servers they have.
---
An MCP server is a separate program exposing tools over the Model Context
Protocol. CuaCode starts the server, asks what tools it has, and calls them.

Most requests need only the first part of this page, registering a server that
already exists. That is a few lines of JSON. Write a server only when none exists
for the job.

If every CuaCode user should have the feature, write a tool in `tools/` instead.

## Registering

Register servers in the user's file:

```
integrations/mcp/servers.json    comes with the app and stays empty
~/.cuacode/mcp/servers.json      the user's, which wins if both have a name
```

```json
{
  "mcpServers": {
    "spotify": {
      "command": "python3",
      "args": ["/absolute/path/to/server.py"],
      "description": "One line. This is all you see until you load the server.",
      "platform": "darwin"
    }
  }
}
```

| field | |
|---|---|
| `command` | The program. `python3` and `python` mean the interpreter that runs CuaCode. |
| `args` | Argument list. `~` is expanded. Use absolute paths, because the server does not run in the repo. |
| `env` | Extra environment variables. Put API keys here. |
| `cwd` | Working directory for the server process. |
| `description` | One line for the model. It decides from this line whether to load the server. |
| `platform` | `darwin`/`linux`/`windows`. The server is not offered anywhere else. |
| `enabled` | `false` hides it without deleting the entry. |

The file is read again every turn, so a new server works from the next turn. The user
does not have to restart.

Do not add servers to the repo's `servers.json`. A server runs with the user's
privileges, and most are personal or work on one OS only. Register them in
`~/.cuacode`, with `platform` when they need one OS.

### Then check it

```bash
python3 -c "
from tools.loader import load_tools, dispatch
reg = load_tools('tools')
print(dispatch(reg, 'mcp', {'action': 'load', 'server': '<name>'}))"
```

Or just call the `mcp` tool: `list` shows what is registered and whether it is
up, `load` starts one and returns its tools.

When it fails, the error includes the server's stderr. Common causes are a relative
path in `args`, a package missing from the interpreter that ran it, and a server that
prints something else to stdout.

## Writing one

`integrations/mcp/servers/spotify/server.py` is a complete example that uses only the
standard library. Copy its structure.

A server needs three methods. Every message is one JSON object on one line.

```python
import json, sys

TOOLS = [{"name": "do_thing",
          "description": "What it does, written for the model.",
          "inputSchema": {"type": "object", "additionalProperties": False,
                          "properties": {"x": {"type": "string", "description": "..."}},
                          "required": ["x"]}}]

def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n"); sys.stdout.flush()

for line in sys.stdin:
    if not line.strip(): continue
    msg = json.loads(line)
    mid, method = msg.get("id"), msg.get("method")
    if mid is None: continue                      # notification: nothing to answer
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {
            "protocolVersion": (msg.get("params") or {}).get("protocolVersion", "2025-06-18"),
            "capabilities": {"tools": {"listChanged": False}},
            "serverInfo": {"name": "mine", "version": "1.0.0"}}})
    elif method == "tools/list":
        send({"jsonrpc": "2.0", "id": mid, "result": {"tools": TOOLS}})
    elif method == "tools/call":
        params = msg.get("params") or {}
        text = run_tool(params["name"], params.get("arguments") or {})
        send({"jsonrpc": "2.0", "id": mid, "result": {
            "content": [{"type": "text", "text": text}], "isError": False}})
    else:
        send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": "no such method"}})
```

- Print only protocol messages to stdout. Any other `print` breaks the client. Write
  diagnostics to stderr, which CuaCode quotes when a server dies.
- When a tool fails, return a result with `isError: true` and the reason in words,
  such as "Spotify is not running". Use JSON-RPC errors only for unknown methods and
  malformed requests.
- Return JSON in the text block. CuaCode parses it, and the model gets an object.
- Catch exceptions around the dispatch, so that one bad request does not stop the
  server.

Add a `--selftest` option that calls a few tools and prints the results, so that you
and the user can check the server without a client.

## What the agent sees

The agent sees only server names and descriptions until it calls `load`. Write the
`description` in the config so that it says when the server is useful.

`integrations/mcp/README.md` describes the client, the protocol and the Spotify server's
two limits.
