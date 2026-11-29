"""The Builder's `web_search` (`tools/_builder_handlers.py`) through Python's own code.

Run with the snapshot's own interpreter, from the repository root:

    .venv/Scripts/python.exe -I crates/sylvia-agent/tests/vectors/generate_web_search_vectors.py

Written to `web_search_vectors.<platform>.json` (`windows` or `linux`). The two platforms' 0.4.1
owners ship different `html.parser` tokenizers: Windows CPython 3.12.11's, and on Linux the HTML5
one CPython took into 3.12.12 (the AppImage's standalone 3.12.13, code for code the same as the
Linux reference Ubuntu 3.12.3's backport), so each platform records its own:

- `unescape`: `html.unescape` on edge cases and a seeded fuzz corpus;
- `pages`: `_SearchResultParser().feed(page)` and its `results` (or the exception), on pages
  that reach each tokenizer branch and on seeded fuzzed pages;
- `urls`: `_search_result_url(raw)` (or the exception), including `urlsplit`'s refusals;
- `tool`: `tool_web_search(params, None)` end to end against a local raw-socket server, whose
  routes are recorded so the Rust test serves the same bytes. `httpx.get` is wrapped only to
  send DuckDuckGo's request to the case's local address; its parameters, headers, timeout and
  redirects are Python's own. Each case records the outcome (or the exception) and the requests
  the server saw (method, target, `User-Agent`, `Accept`).

Two runs give identical bytes (the read-timeout case takes httpx's 15 s). Reference tooling only.
"""

from __future__ import annotations

import html
import json
import random
import socket
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[3]
sys.path.insert(0, str(REPOSITORY / "src"))

import httpx  # noqa: E402

from sylvia_gm.tools import _builder_handlers  # noqa: E402
from sylvia_gm.tools._builder_handlers import (  # noqa: E402
    _search_result_url,
    _SearchResultParser,
    tool_web_search,
)

PLATFORM = "windows" if sys.platform == "win32" else "linux"
OUT = HERE / f"web_search_vectors.{PLATFORM}.json"
ENDPOINT = "https://html.duckduckgo.com/html/"


def raised(error: Exception) -> dict:
    return {"raises": type(error).__name__, "message": str(error)}


# ── Pure functions ──────────────────────────────────────────────────────────────────────────

UNESCAPE_CASES = [
    "", "plain", "&", "&&", "&;", "&#;", "&#x;", "&#X41;", "&#65", "&#65;", "&#065;x", "&#x41g",
    "&amp;", "&amp", "&ampx", "&AMP;", "&notin;", "&notit;", "&noti", "&not", "&Aacute", "&aacute;",
    "&#0;", "&#13;", "&#x80;", "&#x9F;", "&#x81;", "&#xD800;", "&#xDFFF;", "&#x10FFFF;", "&#x110000;",
    "&#1114112;", "&#99999999999999999999999;", "&#x1;", "&#xB;", "&#xFDD0;", "&#xFFFE;", "&#x1FFFF;",
    "&abcdefghijklmnopqrstuvwxyzabcdef;", "&abcdefghijklmnopqrstuvwxyzabcdefg;", "&lt&gt", "&lt;&gt;",
    "a &amp b", "&\x1cx;", "&\rlt;", "&lt\r", "&#x26;amp;", "&amp;lt;", "caf&eacute; &copy 2026",
    "&thinsp;&ThinSpace;", "&nbsp", "&nbspx", "&NotEqualTilde;", "&nGt;", "&é;", "&#x1F600;",
]

PAGE_CASES = [
    '<a class="result__a" href="https://example.com/a">Title A</a>'
    '<a class="result__snippet" href="#">Snippet A</a>',
    '<div class="result"><h2><a rel="nofollow" class="result__a" '
    'href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2Fpage%3Fq%3D1&amp;rut=abc">'
    'Example <b>Org</b> &amp; Co</a></h2><a class="result__snippet" '
    'href="//duckduckgo.com/l/?uddg=x">An <b>example</b>\n  snippet&nbsp;here</a></div>',
    "<A CLASS='result__a extra' HREF='https://x.test/'>Upper</A><A class=result__snippet>S</A>",
    '<a class="x result__a" href=https://bare.test/path>Bare</a><a class=" result__snippet ">D</a>',
    '<a class="result__a" href="https://t.test/">No snippet</a>',
    '<a class="result__snippet">Orphan snippet</a>',
    '<a class="result__a">No href</a><a class="result__snippet">S</a>',
    '<a class="result__a" href="https://e.test/"></a><a class="result__snippet">Empty title</a>',
    '<script>var x = \'<a class="result__a" href="https://no.test/">x</a>\';</script>'
    '<a class="result__a" href="https://yes.test/">Yes</a><a class="result__snippet">S</a>',
    "<style>a.result__a { }</style><a class=result__a href=https://s.test/>T</a><a class=result__snippet>D</a>",
    "<!-- <a class=result__a href=https://c.test/>c</a> --><a class=result__a href=https://d.test/>D</a>"
    "<a class=result__snippet>S</a>",
    "<!DOCTYPE html><?xml version='1.0'?><!bogus><a class=result__a href=https://e.test/>E</a>"
    "<a class=result__snippet>S</a>",
    "<![CDATA[ <a class=result__a href=https://f.test/>f</a> ]]><a class=result__a href=https://g.test/>G</a>"
    "<a class=result__snippet>S</a>",
    "<![if !IE]><a class=result__a href=https://h.test/>H</a><a class=result__snippet>S</a><![endif]>",
    "<![unknown[ x ]]><a class=result__a href=https://i.test/>I</a>",
    "<![",
    "<![1bad]>",
    '<a class="result__a" href="https://j.test/"/><a class="result__snippet">Self closing</a>',
    '<a class="result__a" href="https://k.test/">K</ a ><a class="result__snippet">S</a >',
    "<a class=result__a href=https://l.test/>L</a junk='>'><a class=result__snippet>S</></a>",
    "<a class=result__a href=https://m.test/>M<a class=result__snippet>S</a>",
    '<a class="result__a" href="https://n.test/" >N</a><a class="result__snippet" >S',
    '<a class="result__a" href="https://o.test/">O</a><a class="result__snippet">S</a> trailing &amp',
    '<a class="result__a" href="https://p.test/">P &amp</a><a class="result__snippet">S</a>',
    '<a class="result__a" href="https://q.test/" / >Q</a><a class="result__snippet">S</a>',
    "<a class=result__a href=https://r.test/ x=1 y='2' z=\"3\" w>R</a><a class=result__snippet>S</a>",
    "<a class=result__a href=https://s.test/ class=other>Dup</a><a class=result__snippet>S</a>",
    "<a href=https://t.test/ class=result__a\x1c>Odd space</a><a class=result__snippet>S</a>",
    "<a\nclass=result__a\thref=https://u.test/>Tabs</a><a\rclass=result__snippet>S</a>",
    "<a class=result__a href=https://v.test/>V</a><a class=result__snippet>S</a><p>&lt;b&gt;</p>",
    "< a class=result__a>not a tag</a>",
    "<a class=result__a href=\"https://w.test/?a=1&amp;b=2\">W</a><a class=result__snippet>S</a>",
    "<a class=result__a href='//duckduckgo.com/l/?uddg=https%3A%2F%2Fz.test%2F%E2%82%AC&rut=1'>Z</a>"
    "<a class=result__snippet>Euro</a>",
    "<a class=result__a href='//[::1]/l/?uddg=https%3A%2F%2Fv6.test%2F'>V6</a><a class=result__snippet>S</a>",
    "<a class=result__a href='//[1.2.3.4]/'>V4</a><a class=result__snippet>S</a>",
    "<a class=result__a href='//[bad/'>Bad</a><a class=result__snippet>S</a>",
    "<SCRIPT>x</script ><a class=result__a href=https://y.test/>Y</a><a class=result__snippet>S</a>",
    "<script>x</scrİpt><a class=result__a href=https://n.test/>No</a></script>"
    "<a class=result__a href=https://after.test/>After</a><a class=result__snippet>S</a>",
    "<script>x</ſcript><a class=result__a href=https://long-s.test/>L</a><a class=result__snippet>S</a>",
    "<a class=result__a href=https://é.test/>Accent</a><a class=result__snippet>S</a>",
    "<a class=result__a href='http://ex℀ample.com/?uddg=x'>NFKC</a><a class=result__snippet>S</a>",
    "<p>text before & after</p><a class=result__a href=https://amp.test/>A</a><a class=result__snippet>S</a>",
    # An attribute's own references: the class only matches once unescaped, and the link is
    # unescaped again by `_search_result_url`.
    '<a class="result&#95;_a" href="https://attr.test/?x=&amp;lt;">Attr</a><a class="result__snippet">S</a>',
    # A start tag cut by a NUL is passed on raw, its reference unread.
    "<a class=result__a href=https://raw.test/>T <b&amp;\x00>x</a><a class=result__snippet>S</a>",
    # U+001C is whitespace to Python's `re`: it ends a bare value before the next attribute.
    "<a class=result__a\x1chref=https://ws.test/>T</a><a class=result__snippet>S</a>",
    # The HTML5 tokenizer's own branches (the Linux owner's): escapable raw text, more raw-text
    # elements, `plaintext`, HTML5 comment ends, `</` forms and `<![` sections.
    "<title>&amp; <a class=result__a href=https://t.test/>in title</a></title>"
    "<a class=result__a href=https://after-title.test/>T &amp; U</a><a class=result__snippet>S</a>",
    "<textarea><a class=result__a href=https://in.test/>x</a></TEXTAREA >"
    "<a class=result__a href=https://out.test/>Out</a><a class=result__snippet>S</a>",
    "<xmp><a class=result__a href=https://xmp.test/>x</a></xmp><a class=result__a href=https://y.test/>Y</a>"
    "<a class=result__snippet>S</a>",
    "<iframe>&amp;</iframe><noembed>x</noembed><noframes>y</noframes><noscript>z</noscript>"
    "<a class=result__a href=https://frames.test/>F</a><a class=result__snippet>S</a>",
    "<a class=result__a href=https://plain.test/>P</a><a class=result__snippet>S</a><plaintext></a>rest",
    "<a class=result__a href=https://plain2.test/>P<plaintext>&amp;</a><a class=result__snippet>S</a>",
    "<script>x</script/><a class=result__a href=https://slash.test/>S</a><a class=result__snippet>D</a>",
    "<script>x</scriptx></script\t><a class=result__a href=https://tab.test/>T</a><a class=result__snippet>D</a>",
    "<!-- x --!><a class=result__a href=https://bang.test/>B</a><a class=result__snippet>S</a>",
    "<!--><a class=result__a href=https://abrupt.test/>A</a><a class=result__snippet>S</a>",
    "<!---><a class=result__a href=https://abrupt2.test/>A</a><a class=result__snippet>S</a>",
    "<!-- open <a class=result__a href=https://open.test/>O</a>",
    "<a class=result__a href=https://e1.test/>E</a></ x><a class=result__snippet>S</a>",
    "<a class=result__a href=https://e2.test/>E</a></1><a class=result__snippet>S</a></>",
    "<a class=result__a href=https://e3.test/>E</a extra=\"x\" / ><a class=result__snippet>S</a>",
    "<![ x ]><a class=result__a href=https://ms.test/>M</a><a class=result__snippet>S</a>",
    "<![x><a class=result__a href=https://ms2.test/>M</a><a class=result__snippet>S</a>",
    "<![cdata[ x ]]><a class=result__a href=https://lower.test/>L</a><a class=result__snippet>S</a>",
    "<!DOCTYPE><a class=result__a href=https://dt.test/>D</a><a class=result__snippet>S</a>",
    "<a class=result__a href=https://u.test/\x1c x=1>U</a><a class=result__snippet>S</a>",
    "<a/class=result__a/href=https://sl.test/>Slashes</a><a class=result__snippet>S</a>",
    "<a class=result__a href=https://open-tag.test/",
    # Raw text and escapable raw text inside a result's own fields, and a `>` inside CDATA.
    "<a class=result__a href=https://tt.test/>A<title>&amp;</title></a><a class=result__snippet>S</a>",
    "<a class=result__a href=https://xm.test/>A<xmp>&amp;<b></xmp></a><a class=result__snippet>S</a>",
    "<![CDATA[ > <a class=result__a href=https://cd.test/>C</a><a class=result__snippet>S</a> ]]>",
]

URL_CASES = [
    "", "https://example.com/plain", "//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa%3Fb%3D1&rut=x",
    "/l/?uddg=&uddg=second", "/l/?uddg", "/l/?rut=1&uddg=a+b%20c", "/l/?uddg=%E2%82%AC", "/l/?uddg=%E2%82",
    "/l/?uddg=%zz", "/l/?uddg=x#frag?uddg=y", "/l/#?uddg=y", "?uddg=1;uddg=2", "  \x00\t//d.test/?uddg=%41",
    "&amp;uddg=1", "/l/?uddg=1&amp;x=2", "//[::1]/l/?uddg=v6", "//[::1%25eth0]/?uddg=scope", "//[::1%]/",
    "//[1.2.3.4]/", "//[v1.x]/", "//[v1.]/", "//[vz.x]/", "//[bad/", "//a]b/", "//x[::1]/", "//[::1]x/",
    "//[::1]:80/?uddg=port", "//u@[::1]/?uddg=user", "//[::ffff:1.2.3.4]/?uddg=mapped", "//[]/",
    "http://ex℀ample.com/?uddg=x", "http://exémple.com/?uddg=accent", "http://Ａ.test/?uddg=wide",
    "javascript:alert(1)?uddg=js", "1http://x/?uddg=digit", "http://x/?UDDG=upper", "http://x/?%75ddg=quoted",
]


def fuzz_strings(seed: int, count: int, alphabet: str, length: int) -> list[str]:
    generator = random.Random(seed)
    return ["".join(generator.choice(alphabet) for _ in range(generator.randint(0, length))) for _ in range(count)]


def fuzz_pages(seed: int, count: int) -> list[str]:
    generator = random.Random(seed)
    pieces = [
        "<a class=result__a href=https://f.test/>", '<a class="result__snippet">', "</a>", "<b>", "</b>",
        "<script>", "</script>", "<style>", "</style>", "<!--", "-->", "<!x>", "<![CDATA[", "]]>", "<?p>",
        "&amp;", "&", "&#", "&#x4", "<", ">", "/", "'", '"', "=", " ", "\n", "\x1c", "text", "<a/", "</",
        "<a class='result__a' href='//duckduckgo.com/l/?uddg=https%3A%2F%2Fq.test%2F&rut=1'>", "<A CLASS=RESULT__A>",
        "<!DOCTYPE html>", "<br/>", "</ a>", "<a href=x class=result__snippet/>", "&lt;", "&nbsp", "é",
    ]
    return ["".join(generator.choice(pieces) for _ in range(generator.randint(1, 24))) for _ in range(count)]


def fuzz_pages_html5(seed: int, count: int) -> list[str]:
    """Pages from the pieces where the two tokenizers part."""
    generator = random.Random(seed)
    pieces = [
        "<a class=result__a href=https://f.test/>", '<a class="result__snippet">', "</a>", "<title>", "</title>",
        "<textarea>", "</textarea>", "<xmp>", "</xmp>", "<plaintext>", "<script>", "</script/>", "</SCRIPT\t>",
        "<!--", "-->", "--!>", "<!-->", "<![", "]>", "<![CDATA[", "]]>", "</>", "</ ", "</1>", "&amp;", "&",
        "\x1c", "\t", " ", "/", "=", "'", "text", "<b>", "</b >", "<a/", "x=1", "<!DOCTYPE>",
    ]
    return ["".join(generator.choice(pieces) for _ in range(generator.randint(1, 20))) for _ in range(count)]


def parse(page: str) -> dict:
    parser = _SearchResultParser()
    try:
        parser.feed(page)
    except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
        return raised(error)
    return {"ok": parser.results}


def result_url(raw: str) -> dict:
    try:
        return {"ok": _search_result_url(raw)}
    except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
        return raised(error)


# ── The tool against a local server ─────────────────────────────────────────────────────────

RESULT_PAGE = (
    '<html><head><meta charset="utf-8"><script>var r = "<a class=result__a>no</a>";</script></head><body>'
    '<div class="result"><a rel="nofollow" class="result__a" '
    'href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fone.test%2Fa&amp;rut=1">One &amp; Only</a>'
    '<a class="result__snippet" href="//duckduckgo.com/l/?uddg=x">The <b>first</b> result.</a></div>'
    '<div class="result"><a rel="nofollow" class="result__a" href="https://two.test/">Two</a>'
    '<a class="result__snippet">Second &nbsp; result</a></div>'
    '<div class="result"><a class="result__a" href="https://three.test/">Three</a>'
    '<a class="result__snippet">Third</a></div>'
    "</body></html>"
)


def page_route(body: bytes, content_type: str = "text/html; charset=utf-8", status: int = 200) -> dict:
    return {"kind": "page", "status": status, "content_type": content_type, "body_hex": body.hex()}


def redirect_chain(hops: int, final: str = "/page") -> dict:
    routes = {f"/r/{index}": {"kind": "redirect", "status": 302, "location": f"/r/{index + 1}"} for index in range(hops)}
    routes[f"/r/{hops}"] = {"kind": "redirect", "status": 302, "location": final}
    routes = {path: route for path, route in routes.items()}
    routes[final] = page_route(RESULT_PAGE.encode("utf-8"))
    return routes


TOOL_CASES = [
    {"name": "results", "params": {"query": "rift guide"}, "routes": {"/html/": page_route(RESULT_PAGE.encode())}},
    {"name": "a limit", "params": {"query": "rift", "limit": 2}, "routes": {"/html/": page_route(RESULT_PAGE.encode())}},
    {"name": "an encoded query", "params": {"query": "  glass & harbour *~ café +1  ", "limit": 1},
     "routes": {"/html/": page_route(RESULT_PAGE.encode())}},
    {"name": "a Latin-1 page", "params": {"query": "latin"},
     "routes": {"/html/": page_route(RESULT_PAGE.replace("Two", "Twé").encode("latin-1"),
                                     "text/html; charset=ISO-8859-1")}},
    {"name": "no charset, not UTF-8", "params": {"query": "bytes"},
     "routes": {"/html/": page_route(RESULT_PAGE.replace("Two", "Twé").encode("latin-1"), "text/html")}},
    {"name": "not found", "params": {"query": "x"}, "routes": {"/html/": page_route(b"missing", status=404)}},
    {"name": "unavailable", "params": {"query": "x"}, "routes": {"/html/": page_route(b"busy", status=503)}},
    {"name": "a final 304", "params": {"query": "x"}, "routes": {"/html/": page_route(b"", status=304)}},
    {"name": "twenty redirects", "params": {"query": "hops"},
     "routes": {"/html/": {"kind": "redirect", "status": 302, "location": "/r/1"}, **redirect_chain(19)}},
    {"name": "twenty-one redirects", "params": {"query": "hops"},
     "routes": {"/html/": {"kind": "redirect", "status": 302, "location": "/r/1"}, **redirect_chain(20)}},
    {"name": "a refused connection", "params": {"query": "x"}, "routes": None},
    {"name": "no response", "params": {"query": "x"}, "routes": {"/html/": {"kind": "drop"}}},
    {"name": "a truncated body", "params": {"query": "x"}, "routes": {"/html/": {"kind": "truncate", "length": 100,
                                                                              "body_hex": b"<html>".hex()}}},
    {"name": "a read timeout", "params": {"query": "x"}, "routes": {"/html/": {"kind": "stall"}}},
    {"name": "a parser exception", "params": {"query": "x"},
     "routes": {"/html/": page_route(b"<![unknown[ x ]]><a class=result__a href=https://i.test/>I</a>")}},
    {"name": "a link exception", "params": {"query": "x"},
     "routes": {"/html/": page_route(b"<a class=result__a href='//[bad/'>Bad</a><a class=result__snippet>S</a>")}},
    {"name": "an empty query", "params": {"query": "   "}, "routes": {}},
    {"name": "no query", "params": {}, "routes": {}},
    {"name": "a zero limit", "params": {"query": "x", "limit": 0}, "routes": {}},
    {"name": "a large limit", "params": {"query": "x", "limit": 11}, "routes": {}},
    {"name": "a text limit", "params": {"query": "x", "limit": "5"}, "routes": {}},
    {"name": "a float limit", "params": {"query": "x", "limit": 5.0}, "routes": {}},
    {"name": "a boolean limit", "params": {"query": "x", "limit": True}, "routes": {}},
]

REASONS = {200: "OK", 302: "Found", 304: "Not Modified", 404: "Not Found", 503: "Service Unavailable"}


class RawServer:
    """One case's routes on a loopback port, as raw HTTP/1.1 bytes (the Rust test's twin)."""

    def __init__(self, routes: dict) -> None:
        self.routes = routes
        self.requests: list[dict] = []
        self.listener = socket.socket()
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen(8)
        self.port = self.listener.getsockname()[1]
        self.closing = False
        self.thread = threading.Thread(target=self.serve, daemon=True)
        self.thread.start()

    def serve(self) -> None:
        while not self.closing:
            try:
                connection, _ = self.listener.accept()
            except OSError:
                return
            if self.closing:
                connection.close()
                return
            threading.Thread(target=self.answer, args=(connection,), daemon=True).start()

    def answer(self, connection: socket.socket) -> None:
        with connection:
            head = b""
            while b"\r\n\r\n" not in head:
                chunk = connection.recv(65536)
                if not chunk:
                    return
                head += chunk
            lines = head.split(b"\r\n\r\n", 1)[0].decode("latin-1").split("\r\n")
            method, target, _ = lines[0].split(" ", 2)
            headers = {}
            for line in lines[1:]:
                name, _, value = line.partition(":")
                headers[name.strip().lower()] = value.strip()
            self.requests.append({"method": method, "target": target, "user_agent": headers.get("user-agent"),
                                  "accept": headers.get("accept")})
            route = self.routes.get(target.split("?", 1)[0])
            if route is None or route["kind"] == "drop":
                return
            if route["kind"] == "stall":
                deadline = time.monotonic() + 30
                connection.settimeout(0.2)
                while time.monotonic() < deadline and not self.closing:
                    try:
                        if not connection.recv(1):
                            return
                    except socket.timeout:
                        continue
                    except OSError:
                        return
                return
            if route["kind"] == "redirect":
                status, body, extra = route["status"], b"", f"Location: {route['location']}\r\n"
                content_type = "text/html"
                length = 0
            elif route["kind"] == "truncate":
                status, body, extra = 200, bytes.fromhex(route["body_hex"]), ""
                content_type = "text/html"
                length = route["length"]
            else:
                status, body, extra = route["status"], bytes.fromhex(route["body_hex"]), ""
                content_type = route["content_type"]
                length = len(body)
            response = (f"HTTP/1.1 {status} {REASONS[status]}\r\nContent-Type: {content_type}\r\n{extra}"
                        f"Content-Length: {length}\r\nConnection: close\r\n\r\n").encode("latin-1") + body
            connection.sendall(response)

    def close(self) -> None:
        self.closing = True
        try:
            socket.create_connection(("127.0.0.1", self.port), timeout=1).close()
        except OSError:
            pass
        self.listener.close()
        self.thread.join(timeout=5)


def free_port() -> int:
    probe = socket.socket()
    probe.bind(("127.0.0.1", 0))
    port = probe.getsockname()[1]
    probe.close()
    return port


def run_tool(case: dict) -> dict:
    server = RawServer(case["routes"]) if case["routes"] is not None else None
    port = server.port if server is not None else free_port()
    local = f"http://127.0.0.1:{port}/html/"
    original = httpx.get

    def routed(url, *args, **kwargs):
        assert url == ENDPOINT, url
        return original(local, *args, **kwargs)

    _builder_handlers.httpx.get = routed
    try:
        try:
            outcome = {"ok": tool_web_search(dict(case["params"]), None)}
        except Exception as error:  # noqa: BLE001 - the failure is the recorded behaviour
            outcome = raised(error)
    finally:
        _builder_handlers.httpx.get = original
        if server is not None:
            server.close()
    return {"name": case["name"], "params": case["params"], "routes": case["routes"], "outcome": outcome,
            "requests": server.requests if server is not None else []}


def main() -> None:
    unescape_inputs = UNESCAPE_CASES + fuzz_strings(7, 400, "&#;xX0123456789abcfAmplgtnoi \t\n\x1c<", 16)
    page_inputs = PAGE_CASES + fuzz_pages(11, 400) + fuzz_pages_html5(13, 300)
    record = {
        "python": ".".join(map(str, sys.version_info[:2])),
        "platform": PLATFORM,
        "httpx": httpx.__version__,
        "unescape": [[text, html.unescape(text)] for text in unescape_inputs],
        "pages": [{"page": page, "outcome": parse(page)} for page in page_inputs],
        "urls": [{"raw": raw, "outcome": result_url(raw)} for raw in URL_CASES],
        "tool": [run_tool(case) for case in TOOL_CASES],
    }
    OUT.write_bytes((json.dumps(record, indent=1, ensure_ascii=True) + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
