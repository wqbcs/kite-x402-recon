#!/usr/bin/env python3
"""A JSON-RPC node whose tip jumps sixty blocks on every read.

The point is not realism: it is a chain that grows faster than the configured
ten-block lookback, so two consecutive `serve --watch` passes cannot touch and
the report ends up carrying a `coverage` member. `eth_getLogs` answers empty, so
the backfill that follows reads a real range and finds no transfers in it.
"""

import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

PORT = 19001
STEP = 60
# A second run of the node starts where the first one left the tip, so a
# backfill of the range the earlier report named is not above the current head.
START = int(sys.argv[1]) if len(sys.argv) > 1 else 0
calls = {"tip": START}


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        length = int(self.headers.get("Content-Length", 0))
        body = json.loads(self.rfile.read(length) or b"{}")
        method = body.get("method")
        if method == "eth_chainId":
            result = "0x940"
        elif method == "eth_blockNumber":
            calls["tip"] += 1
            result = hex(1000 + STEP * calls["tip"])
        elif method == "eth_getLogs":
            result = []
        else:
            result = None
        payload = json.dumps(
            {"jsonrpc": "2.0", "id": body.get("id"), "result": result}
        ).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    HTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
