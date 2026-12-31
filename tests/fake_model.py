"""A model that does what it is told, for tests that need whole workers and not a real one.

It speaks the openai dialect: point `OPENAI_BASE_URL` at it. The newest message with a
line that starts with `DO:` is the script, one step for each request, with ` ; ` between them:

    DO: SAY hello ; SHELL echo hi ; SLOW 20 ; ASK which one ; SPAWN Title => SAY one & SAY two

`=>` ends the title of a child and `&` separates the steps in its task. After the last step it
says `finished`. `SLOW` writes a word every 0.1 seconds, and then runs `true` if there is another
step, because a round without a call ends the turn. `BG` runs a command in the background, and `JOB`
is a call of the background tool. A message with a report from a child is answered with `heard`, and what was asked
of the model is kept in `REQUESTS`.
"""
import json, re, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

REQUESTS = []


def words(message: dict) -> str:
    content = message.get("content")
    if isinstance(content, list): content = "\n".join(p.get("text") or "" for p in content if isinstance(p, dict))
    return content or ""


def step(messages: list) -> tuple:
    """What to do now: a verb and what it is about."""
    asked = [i for i, m in enumerate(messages) if m["role"] == "user" and re.search(r"^(DO:|<child_|This started a turn)", words(m), re.M)]
    if not asked: return "SAY", "nothing to do"
    said = words(messages[asked[-1]])
    if "<child_question" in said and "ANSWER" in json.dumps(messages):
        if not any(m["role"] == "assistant" for m in messages[asked[-1]:]): return "ANSWER", said
        return "SAY", "answered it"
    script = re.findall(r"^DO: *(.*)", said, re.M)
    if not script: return "SAY", "heard " + ", ".join(re.findall(r'title="([^"]*)"', said))
    steps = script[-1].split(" ; ")
    done = sum(m["role"] == "assistant" for m in messages[asked[-1]:])
    verb, _, rest = (steps[done] if done < len(steps) else "SAY finished").partition(" ")
    if verb == "SLOW" and done + 1 < len(steps): verb = "SLOW+"
    return verb, rest


def call(verb: str, rest: str, messages: list):
    """The tool call a step is, or None for one that is only words."""
    if verb == "SHELL": return "shell", {"command": rest}
    if verb == "BG": return "shell", {"command": rest, "background": True}
    if verb == "JOB": return "background", json.loads(rest)
    if verb == "ASK": return "ask_user", {"questions": [{"question": rest, "options": ["Red", "Blue"]}]}
    if verb in ("SPAWN", "SPAWNWAIT"):
        title, _, task = rest.partition(" => ")
        title, _, more = title.partition(" @")
        return "child", {"action": "spawn", "title": title, "task": "DO: " + task.replace(" & ", " ; "),
                         **json.loads(more or "{}"), **({"wait": True} if verb == "SPAWNWAIT" else {})}
    if verb == "CHILD": return "child", json.loads(rest)
    if verb in ("SEND", "SENDASKED"):
        child = re.findall(r'child_id\W+([\w-]+)', json.dumps(messages))[0]
        return "child", {"action": "send", "child_id": child, "text": "DO: " + rest, **({"user_asked": True} if verb == "SENDASKED" else {})}
    if verb == "ANSWER":
        ids = {k: re.search(rf'{k}="([^"]*)"', rest).group(1) for k in ("task_id", "question_id")}
        return "child", {"action": "answer", "answer": "Blue", **ids}


def filled(form: dict):
    """Something that fits in this field."""
    kind = form.get("type")
    if kind == "array": return [filled(form.get("items") or {})]
    if kind == "object": return {k: filled(v) for k, v in (form.get("properties") or {}).items()}
    return {"boolean": True, "integer": 1, "number": 1}.get(kind) or (form.get("enum") or ["what was done"])[0]


class Model(BaseHTTPRequestHandler):
    def do_GET(self):
        raw = json.dumps({"object": "list", "data": [{"id": "fake-1", "object": "model", "created": 0, "owned_by": "test"}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_POST(self):
        asked = json.loads(self.rfile.read(int(self.headers["content-length"])))
        REQUESTS.append({**asked, "at": time.time()})
        verb, rest = step(asked["messages"])
        # An agent with a form to fill in, as the one is that writes the summary of a chat.
        form = next((t["function"] for t in asked.get("tools") or [] if t["function"]["name"] == "submit_result"), None)
        if form: verb, rest = "FILL", form["parameters"]
        if verb == "FAIL":
            self.send_response(400)
            self.end_headers()
            return self.wfile.write(b'{"error": {"message": "the model said no"}}')
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        try:
            if verb == "FILL": self.call("submit_result", {k: filled(v) for k, v in rest["properties"].items()})
            elif made := call(verb, rest, asked["messages"]):
                name, args = made
                self.part({"reasoning_content": f"I will use {name}."})
                self.call(name, args)
            elif verb in ("SLOW", "SLOW+"):
                for n in range(int(rest)):
                    self.part({"content": f"word{n} "})
                    time.sleep(0.1)
                if verb == "SLOW+": self.call("shell", {"command": "true"})
            else:
                for word in rest.replace("\\n", "\n").split(" "): self.part({"content": word + " "})
            self.part({}, "stop", {"prompt_tokens": 100, "completion_tokens": 10, "total_tokens": 110})
            self.wfile.write(b"data: [DONE]\n\n")
        except (BrokenPipeError, ConnectionResetError): pass

    def call(self, name: str, args: dict):
        self.part({"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": {"name": name, "arguments": json.dumps(args)}}]})

    def part(self, delta: dict, end=None, usage=None):
        chunk = {"id": "x", "object": "chat.completion.chunk", "created": 0, "model": "fake-1", "usage": usage,
                 "choices": [{"index": 0, "delta": delta, "finish_reason": end}]}
        self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
        self.wfile.flush()

    def log_message(self, *a): pass


def serve(port: int = 0) -> str:
    """Start it. Returns the address for `OPENAI_BASE_URL`."""
    server = ThreadingHTTPServer(("127.0.0.1", port), Model)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_port}/v1"


if __name__ == "__main__":
    import sys
    print(serve(int((sys.argv[1:] or ["8991"])[0])), flush=True)
    threading.Event().wait()
