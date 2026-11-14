"""Webhook receiver for the event notification scenario: appends one JSON line per POST to the file given as argv[1]
(path, selected headers, parsed body). Optional argv[2] = port. Exits on SIGTERM."""
import json
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

out = sys.argv[1]
port = int(sys.argv[2]) if len(sys.argv) > 2 else 8080
lock = threading.Lock()


class H(BaseHTTPRequestHandler):
    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(n)
        try:
            body = json.loads(raw)
        except Exception:
            body = raw.decode("utf-8", "replace")
        rec = {"path": self.path, "ct": self.headers.get("Content-Type"), "auth": self.headers.get("Authorization"),
               "ua": (self.headers.get("User-Agent") or "")[:20], "body": body}
        with lock:
            with open(out, "a", encoding="utf-8") as f:
                f.write(json.dumps(rec, sort_keys=True) + "\n")
        self.send_response(200)
        self.send_header("Content-Length", "0")
        self.end_headers()

    do_PUT = do_POST

    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def log_message(self, *a):
        pass


ThreadingHTTPServer(("0.0.0.0", port), H).serve_forever()
