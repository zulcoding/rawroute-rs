#!/usr/bin/env python3
"""Deterministic mock OpenAI Responses upstream (SSE). Stdlib only."""
import json, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

EVENTS = [
    {"type": "response.created", "response": {"id": "resp_bench", "model": "gpt-6.2-sol"}},
    {"type": "response.output_text.delta", "delta": "hello "},
    {"type": "response.output_text.delta", "delta": "world"},
    {"type": "response.completed", "response": {"id": "resp_bench",
        "usage": {"input_tokens": 100, "output_tokens": 10,
                  "input_tokens_details": {"cached_tokens": 90},
                  "output_tokens_details": {"reasoning_tokens": 5}}}},
]

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_POST(self):
        self.rfile.read(int(self.headers.get("content-length", 0)))
        body = b"".join(b"data: " + json.dumps(e).encode() + b"\n\n" for e in EVENTS) + b"data: [DONE]\n\n"
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def do_GET(self):
        self.send_response(200); self.send_header("content-type", "application/json"); self.end_headers()
        self.wfile.write(b'{"status":"ok"}')

class Server(ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 512

if __name__ == "__main__":
    import sys
    Server(("127.0.0.1", int(sys.argv[1]) if len(sys.argv) > 1 else 18080), H).serve_forever()
