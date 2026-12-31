#!/usr/bin/env python3
"""brawlonline.net as staging has it: the checkout's website/ as it is on disk (reload to see an edit), what nginx sends
to accounts from the staging accounts server, and a release for the Wii from the test bench's builds
(tools/wii/bench.py publish). Started by `staging.py server up`.

    python -I tools/staging/site.py --port 18097 --accounts-port 18080 --website website --wii run/staging/wii/feed
"""
from __future__ import annotations

import argparse
import http.client
import http.server
import importlib.util
import mimetypes
import re
import sys
import tempfile
import threading
from pathlib import Path
from typing import Any
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[2]
ZIPS = {"BrawlOnline-Wii.zip": True, "BrawlOnline-Wii-Stock-Lag.zip": False}     # tools/wii/release.py ZIPS
HOP = {"connection", "keep-alive", "transfer-encoding", "content-length", "server", "date"}
TYPES = {".woff2": "font/woff2", ".webm": "video/webm", ".mp4": "video/mp4", ".svg": "image/svg+xml", ".js": "text/javascript",
         ".css": "text/css", ".html": "text/html", ".json": "application/json", ".yml": "text/yaml", ".webp": "image/webp"}


def static_file(website: Path, path: str) -> Path | str | None:
    """The file for a URL's path as nginx finds it, the address to go to for a folder without its slash, or None."""
    parts = [p for p in unquote(path).split("/") if p]
    if any(p.startswith(".") or "\\" in p or ":" in p for p in parts):
        return None
    file = website.joinpath(*parts)
    if file.is_file() and not path.endswith("/"):
        return file
    if (file / "index.html").is_file():
        return file / "index.html" if path.endswith("/") else f"/{'/'.join(parts)}/"
    # /r/<code> is one page, which reads the code from the address.
    return website / "r" / "index.html" if re.fullmatch(r"/r/[A-Za-z0-9]{1,16}", path) else None


def byte_range(header: str | None, size: int) -> tuple[int, int] | None:
    """First and last byte asked for: the launcher reads a zip by pieces, a browser a video."""
    m = re.fullmatch(r"bytes=(\d*)-(\d*)", header or "")
    if not m or not (m[1] or m[2]):
        return None
    first = int(m[1]) if m[1] else max(size - int(m[2]), 0)
    last = min(int(m[2]), size - 1) if m[1] and m[2] else size - 1
    return (first, last) if first <= last else None


class WiiRelease:
    """The feed's packages, and the two zips made of them (kept until the feed changes)."""

    def __init__(self, feed: Path) -> None:
        self.feed, self.made, self.zips, self.lock = feed, b"", {}, threading.Lock()

    def file(self, path: str) -> bytes | None:
        folder, _, name = path.rpartition("/")
        if folder == "/updates/launcher" and re.fullmatch(r"latest-wii\.yml|wii-(app|game)-\d+\.bw[cg]", name):
            file = self.feed / name
            return file.read_bytes() if file.is_file() else None
        return self.zip(name) if folder == "/downloads" and name in ZIPS else None

    def zip(self, name: str) -> bytes | None:
        latest = self.feed / "latest-wii.yml"
        if not latest.is_file():
            return None
        with self.lock:
            text = latest.read_bytes()
            if text != self.made:
                self.zips, self.made = self.pack(text.decode()), text
            return self.zips[name]

    def pack(self, text: str) -> dict[str, bytes]:
        spec = importlib.util.spec_from_file_location("wii_release", ROOT / "tools" / "wii" / "release.py")
        assert spec and spec.loader
        release: Any = importlib.util.module_from_spec(spec)
        sys.modules["wii_release"] = release
        spec.loader.exec_module(release)
        feed = release.Feed.parse(text)
        app = (self.feed / f"wii-app-{feed.app}.bwc").read_bytes()[72:]
        game = (self.feed / f"wii-game-{feed.game}.bwg").read_bytes()
        out = {}
        with tempfile.TemporaryDirectory() as tmp:
            for name, less_lag in ZIPS.items():
                release.write_zip(Path(tmp) / name, release.card_files(feed.app, app, feed.game, game, less_lag))
                out[name] = (Path(tmp) / name).read_bytes()
        return out


class Site(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = 60
    website: Path
    accounts: int
    wii: WiiRelease

    def reply(self, status: int, data: bytes, headers: dict[str, str]) -> None:
        self.send_response(status)
        for k, v in headers.items():
            self.send_header(k, v)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def content(self, data: bytes, name: str) -> None:
        suffix = Path(name).suffix
        headers = {"Content-Type": TYPES.get(suffix) or mimetypes.guess_type(name)[0] or "application/octet-stream",
                   "Cache-Control": "no-store", "Accept-Ranges": "bytes"}
        part = byte_range(self.headers.get("Range"), len(data))
        if part:
            headers["Content-Range"] = f"bytes {part[0]}-{part[1]}/{len(data)}"
            return self.reply(206, data[part[0]:part[1] + 1], headers)
        self.reply(200, data, headers)

    def answer(self) -> None:
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        path = urlsplit(self.path).path
        if self.command in ("GET", "HEAD"):
            wii = self.wii.file(path)
            if wii is not None:
                return self.content(wii, path)
            found = static_file(self.website, path)
            if isinstance(found, str):
                return self.reply(301, b"", {"Location": found})
            if found:
                return self.content(found.read_bytes(), found.name)
        # No launcher release is on staging.
        if path.startswith(("/updates/", "/downloads/")):
            return self.reply(404, b"", {})
        self.proxy(body)

    do_GET = do_HEAD = do_POST = do_PUT = do_PATCH = do_DELETE = answer

    def proxy(self, body: bytes) -> None:
        headers = {k: v for k, v in self.headers.items() if k.lower() not in HOP}
        headers["X-Forwarded-For"] = headers["X-Real-IP"] = self.client_address[0]
        link = http.client.HTTPConnection("127.0.0.1", self.accounts, timeout=60)
        try:
            link.request(self.command, self.path, body or None, headers)
            answer = link.getresponse()
            data = answer.read()
        except (OSError, http.client.HTTPException) as e:
            return self.reply(502, f"The staging accounts server did not answer: {e}\n".encode(), {"Content-Type": "text/plain"})
        finally:
            link.close()
        self.reply(answer.status, data, {k: v for k, v in answer.getheaders() if k.lower() not in HOP})


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def handle_error(self, request: Any, client_address: Any) -> None:
        if not isinstance(sys.exc_info()[1], OSError):
            super().handle_error(request, client_address)


def server(port: int, accounts: int, website: Path, wii: Path, host: str = "0.0.0.0") -> Server:
    handler = type("StagingSite", (Site,), {"website": website, "accounts": accounts, "wii": WiiRelease(wii)})
    return Server((host, port), handler)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--port", type=int, required=True)
    p.add_argument("--accounts-port", type=int, required=True)
    p.add_argument("--website", type=Path, default=ROOT / "website")
    p.add_argument("--wii", type=Path, required=True)
    a = p.parse_args()
    server(a.port, a.accounts_port, a.website.resolve(), a.wii.resolve()).serve_forever()


if __name__ == "__main__":
    main()
