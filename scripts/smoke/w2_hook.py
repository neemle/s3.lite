"""Tiny webhook receiver for the notification scenario: POST / appends the JSON body to a list, GET /events returns the list
(JSON), DELETE /events clears it. Listens on :8080. Optional env TOKEN: a POST without 'Authorization: Bearer <TOKEN>' answers 401."""
import json, os, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

EVENTS, LOCK, TOKEN = [], threading.Lock(), os.environ.get("TOKEN", "")


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def _send(self, code, body=b""):
        self.send_response(code); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n)
        if TOKEN and self.headers.get("Authorization") != "Bearer " + TOKEN:
            return self._send(401)
        try:
            doc = json.loads(body)
        except ValueError:
            doc = {"raw": body.decode("latin1")}
        with LOCK:
            EVENTS.append(doc)
        self._send(200)

    def do_GET(self):
        with LOCK:
            self._send(200, json.dumps(EVENTS).encode())

    def do_DELETE(self):
        with LOCK:
            EVENTS.clear()
        self._send(200)


ThreadingHTTPServer(("0.0.0.0", 8080), H).serve_forever()
