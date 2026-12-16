"""Loopback checks for the local exemplars.

A URL is accepted when its scheme is http or https and its host is a
loopback address or the name localhost. These helpers do not resolve DNS
and do not open a socket.
"""

from __future__ import annotations

import functools
import http.client
import ipaddress
import ssl
import urllib.parse
import urllib.request


@functools.cache
def _https_context() -> ssl.SSLContext:
    return ssl.create_default_context()


class DeferredHTTPSHandler(urllib.request.HTTPSHandler):
    """HTTPS handler that loads the system trust store only when an https URL is opened.

    Since Python 3.12, `urllib.request.build_opener()` constructs a default
    `HTTPSHandler`, and that constructor creates an SSL context and loads the
    system trust store at once, even when the opener only ever sends http
    requests. On Windows that reads the system certificate stores. The
    examples build one opener per loopback request, so they pass this handler
    instead: an http request never touches TLS, and an https request uses one
    default verifying context per process.

    The single-file standard-library clients `examples/town-square/client.py`
    and `examples/mls-relay/smoke_client.py` cannot import this module, so
    each carries a copy that its tests compare with this definition.
    """

    def __init__(self) -> None:
        urllib.request.AbstractHTTPHandler.__init__(self)

    def https_open(self, req: urllib.request.Request) -> http.client.HTTPResponse:
        return self.do_open(http.client.HTTPSConnection, req, context=_https_context())


def require_loopback(url: str) -> None:
    parts = urllib.parse.urlsplit(url)
    if parts.scheme not in {"http", "https"}:
        raise ValueError("URL scheme must be http or https")
    if parts.username is not None or parts.password is not None:
        raise ValueError("URL userinfo is rejected")
    try:
        port = parts.port
    except ValueError as error:
        raise ValueError("URL port is invalid") from error
    if port is not None and (port < 1 or port > 65535):
        raise ValueError("URL port is invalid")
    host = parts.hostname
    if host is None or host.endswith("."):
        raise ValueError("URL host must be loopback")
    if host.lower() == "localhost":
        return
    try:
        address = ipaddress.ip_address(host)
    except ValueError as error:
        raise ValueError("URL host must be loopback") from error
    if isinstance(address, ipaddress.IPv6Address) and address.ipv4_mapped is not None:
        raise ValueError("URL host must be loopback")
    if not address.is_loopback:
        raise ValueError("URL host must be loopback")


def loopback_origin(url: str) -> str:
    require_loopback(url)
    parts = urllib.parse.urlsplit(url)
    if parts.path not in {"", "/"} or parts.query or parts.fragment:
        raise ValueError("loopback origin must not include a path, query, or fragment")
    origin = f"{parts.scheme}://{parts.netloc}"
    if url.rstrip("/") != origin:
        raise ValueError("loopback origin must not include a path, query, fragment, or whitespace")
    return origin
