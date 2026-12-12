#!/usr/bin/env python3
"""In-process mock implementing the reference sync protocol over HTTP:
version-numbered object envelopes, since-filtered pulls, multi-object POSTs
with Last-Modified-Version headers and deletion tombstones."""
import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

STATE = {"version": 0, "items": {}, "collections": {}, "deletions": [], "files": {}}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def _send(self, code, payload, version):
        body = json.dumps(payload).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Last-Modified-Version", str(version))
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _since(self):
        query = self.path.split("?", 1)[1] if "?" in self.path else ""
        for part in query.split("&"):
            if part.startswith("since="):
                return int(part[6:])
        return 0

    def _kind(self):
        if "/items" in self.path:
            return "items"
        if "/collections" in self.path:
            return "collections"
        return None

    def _file_key(self):
        if "/items/" not in self.path or not self.path.rstrip("/").endswith("/file"):
            return None
        middle = self.path.split("/items/", 1)[1]
        return middle.split("/file", 1)[0]

    def do_GET(self):
        file_key = self._file_key()
        if file_key is not None:
            blob = STATE["files"].get(file_key)
            if blob is None:
                self.send_response(404)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", str(len(blob)))
            self.end_headers()
            self.wfile.write(blob)
            return
        if "/deleted" in self.path:
            since = self._since()
            out = {"items": [], "collections": [], "searches": [], "tags": []}
            for object_type, key, version in STATE["deletions"]:
                if version > since:
                    out[object_type + "s"].append(key)
            self._send(200, out, STATE["version"])
            return
        kind = self._kind()
        since = self._since()
        objects = [obj for ver, obj in STATE[kind].values() if ver > since]
        self._send(200, objects, STATE["version"])

    def do_PUT(self):
        file_key = self._file_key()
        if file_key is None:
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        length = int(self.headers.get("Content-Length", 0))
        STATE["files"][file_key] = self.rfile.read(length)
        STATE["version"] += 1
        self._send(200, {}, STATE["version"])

    def do_POST(self):
        kind = self._kind()
        length = int(self.headers.get("Content-Length", 0))
        payload = json.loads(self.rfile.read(length) or b"[]")
        successful = {}
        for index, obj in enumerate(payload):
            STATE["version"] += 1
            obj["version"] = STATE["version"]
            obj.setdefault("data", {})["version"] = STATE["version"]
            key = obj.get("key", "")
            STATE[kind][key] = (STATE["version"], obj)
            successful[str(index)] = obj
        self._send(200, {"successful": successful, "success": {}, "unchanged": {}, "failed": {}}, STATE["version"])

    def do_DELETE(self):
        kind = self._kind()
        query = self.path.split("?", 1)[1] if "?" in self.path else ""
        keys = []
        for part in query.split("&"):
            if part.startswith("itemKey=") or part.startswith("collectionKey="):
                keys = part.split("=", 1)[1].split(",")
        for key in keys:
            if key in STATE[kind]:
                del STATE[kind][key]
                STATE["version"] += 1
                STATE["deletions"].append((kind[:-1], key, STATE["version"]))
        self._send(204, {}, STATE["version"])


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 18934
    HTTPServer(("127.0.0.1", port), Handler).serve_forever()
