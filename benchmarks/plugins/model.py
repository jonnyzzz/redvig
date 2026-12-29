"""The only thing that the agents can reach: a model, or a record of its answers.

MODE=live    pass each request on to MODEL_URL
MODE=record  the same, and keep the answers in /tmp/record.json
MODE=replay  give the answers of /tmp/record.json again, in their order. No model is needed

The agents see the model as "model". Its name and address appear in no answer, record, or log.
"""
import http.client
import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Lock
from urllib.parse import urlsplit

MODE = os.environ.get("MODE", "replay")
URL = urlsplit(os.environ.get("MODEL_URL", ""))
NAME = os.environ.get("MODEL_ID", "")
RECORD, LOG = "/tmp/record.json", "/tmp/requests.jsonl"
PATHS = ("/v1/messages", "/v1/responses")
lock = Lock()
answers = json.load(open(RECORD)) if MODE == "replay" else []


def hide(text):
    for secret in (NAME, URL.netloc, URL.hostname):
        if secret:
            text = text.replace(secret, "model")
    return text


def ask(path, request):
    if MODE == "replay":
        with lock:
            return answers.pop(0) if answers else {"status": 500, "type": "application/json", "body": '{"error": "the record has no more answers"}'}
    server = http.client.HTTPConnection(URL.hostname, URL.port, timeout=600)
    try:
        server.request("POST", path, json.dumps(request | {"model": NAME}).encode(), {"Content-Type": "application/json", "anthropic-version": "2023-06-01"})
        response = server.getresponse()
        answer = {"status": response.status, "type": response.getheader("Content-Type", ""), "body": hide(response.read().decode())}
    finally:
        server.close()
    if MODE == "record":
        with lock:
            answers.append(answer)
            json.dump(answers, open(RECORD, "w"), indent=1)
    return answer


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def send(self, status, kind, body):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        self.send(200, "application/json", b'{"object": "list", "data": [{"id": "model", "object": "model"}]}')

    def do_HEAD(self):
        self.send(200, "application/json", b"")

    def do_POST(self):
        path = urlsplit(self.path).path
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if path not in PATHS:
            return self.send(404, "application/json", b'{"error": "not available"}')
        request = json.loads(body)
        try:
            answer = ask(path, request)
        except (OSError, http.client.HTTPException) as e:
            answer = {"status": 502, "type": "application/json", "body": json.dumps({"error": type(e).__name__})}
        with lock, open(LOG, "a") as f:
            f.write(json.dumps({"path": path, "request": request, "status": answer["status"]}) + "\n")
        self.send(answer["status"], answer["type"], answer["body"].encode())


if __name__ == "__main__":
    ThreadingHTTPServer(("0.0.0.0", 8000), Handler).serve_forever()
