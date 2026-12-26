"""The only thing a run can reach over the network: chat completions of the model server.

It hides the address and the name of the model from the agent (the model is "model" here), forwards nothing
else, and writes one JSON line for each request, with the token counts that the server itself reports.

It asks the server for each answer in one piece, and gives it to the agent as the stream that it asked for: on our
network, streams stood still for half a minute, in both conditions.
"""
import http.client
import json
import os
import socket
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

URL = urlsplit(os.environ.get("MODEL_URL", ""))
MODEL = os.environ.get("MODEL_ID", "")
LOG = "/tmp/requests.jsonl"


def connect():
    for attempt in range(5):
        c = http.client.HTTPConnection(URL.hostname, URL.port, timeout=1800)
        try:
            c.connect()
            return c
        except OSError:
            if attempt == 4:
                raise
            time.sleep(1)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def answer(self, code, value):
        body = json.dumps(value).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/v1/models":
            return self.answer(200, {"object": "list", "data": [{"id": "model", "object": "model"}]})
        self.answer(404, {"error": "not available"})

    def do_POST(self):
        request = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if self.path != "/v1/chat/completions":
            return self.answer(404, {"error": "not available"})
        request = json.loads(request)
        if len(request["messages"]) <= 2:
            with open("/tmp/first-request.json", "w") as f:
                json.dump(request, f)
        request["model"] = MODEL
        entry = {"start": time.time(), "messages": len(request["messages"]), "tools": len(request.get("tools") or []),
                 "keys": sorted({k for m in request["messages"] if m["role"] == "assistant" for k in m}),
                 "params": {k: v for k, v in request.items() if k not in ("messages", "tools", "model")}}
        # A request that never gets an answer has no line in the log when the run ends.
        with open("/tmp/asked", "a") as f:
            f.write("1\n")
        request["stream"] = False
        request.pop("stream_options", None)
        try:
            self.forward(json.dumps(request).encode(), entry)
        except (OSError, ValueError, http.client.HTTPException) as e:
            entry["error"] = type(e).__name__
            self.close_connection = True
        finally:
            entry["end"] = time.time()
            with open(LOG, "a") as f:
                f.write(json.dumps(entry) + "\n")

    def forward(self, body, entry):
        server = connect()
        try:
            server.request("POST", "/v1/chat/completions", body, {"Content-Type": "application/json"})
            response = server.getresponse()
            entry["status"] = response.status
            data = response.read()
        finally:
            # Closing the connection makes the server stop a request that the agent gave up.
            server.close()
        data = data.replace(MODEL.encode(), b"model")
        kind = "application/json"
        if response.status == 200:
            answer = json.loads(data)
            entry["usage"] = answer.get("usage")
            if entry["params"].get("stream"):
                data, kind = b"".join(b"data: %s\n\n" % e for e in events(answer)), "text/event-stream"
        self.send_response(response.status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def events(answer):
    """The events of a stream that say the same as an answer in one piece."""
    head = {k: answer[k] for k in ("id", "created", "model") if k in answer} | {"object": "chat.completion.chunk"}
    for choice in answer["choices"]:
        message = {k: v for k, v in choice["message"].items() if v}
        if calls := message.get("tool_calls"):
            message["tool_calls"] = [{"index": i} | call for i, call in enumerate(calls)]
        # As the server does it: the thoughts, then the text, then the calls.
        parts = [{"role": "assistant", "content": ""}]
        parts += [{k: message[k]} for k in ("reasoning_content", "reasoning", "content", "tool_calls") if k in message]
        for part in parts:
            yield json.dumps(head | {"choices": [{"index": choice["index"], "delta": part, "finish_reason": None}]}).encode()
        yield json.dumps(head | {"choices": [{"index": choice["index"], "delta": {}, "finish_reason": choice["finish_reason"]}]}).encode()
    yield json.dumps(head | {"choices": [], "usage": answer.get("usage")}).encode()
    yield b"[DONE]"


class Server(ThreadingHTTPServer):
    address_family = socket.AF_INET
    daemon_threads = True


if __name__ == "__main__":
    Server(("0.0.0.0", 8000), Handler).serve_forever()
