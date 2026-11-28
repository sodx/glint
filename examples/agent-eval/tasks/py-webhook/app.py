"""The shop's webhook endpoint: `python3 app.py` serves POST /webhooks/payments on :8090."""
import json
import os
from http.server import BaseHTTPRequestHandler, HTTPServer

from shop.handlers import dispatch
from shop.logs import get_logger

log = get_logger("shop.webhooks")


def handle_webhook(body: bytes) -> int:
    """Processes one webhook delivery; returns the HTTP status for the provider."""
    event = json.loads(body)
    try:
        dispatch(event)
    except Exception as e:
        log.error("webhook %s failed: %s", event.get("id"), type(e).__name__, exc_info=e)
        return 500
    return 200


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        n = int(self.headers.get("content-length", 0))
        status = handle_webhook(self.rfile.read(n))
        self.send_response(status)
        self.end_headers()


if __name__ == "__main__":
    HTTPServer(("127.0.0.1", int(os.environ.get("PORT", 8090))), Handler).serve_forever()
