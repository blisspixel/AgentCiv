"""Hardened HTTP wire transport: no proxy, no redirect, bounded response reads."""

from __future__ import annotations

from collections.abc import Sequence
import http.client
import ipaddress
import ssl
from typing import Protocol
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, HTTPSHandler, ProxyHandler, Request, build_opener

MAX_RESPONSE_BYTES = 8 * 1024 * 1024
REQUEST_TIMEOUT_SECONDS = 30.0
MAX_URL_BYTES = 8192


class SdkError(RuntimeError):
    """Structured error carrying HTTP/protocol code without exposing credentials."""

    def __init__(self, code: str, message: str, *, status: int | None = None) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.status = status


class NotSentError(SdkError):
    """Pre-flight validation, redirect refusal, or connect/TLS failure before sending."""


class UncertainError(SdkError):
    """Network error occurring after request bytes may have left the process."""


class HttpWire(Protocol):
    def request(
        self,
        method: str,
        url: str,
        *,
        bearer_token: str | None = None,
        body: bytes | None = None,
        headers: Sequence[tuple[str, str]] = (),
    ) -> tuple[int, bytes]: ...


def is_loopback_ip(host: str) -> bool:
    stripped = host.strip("[]")
    try:
        return ipaddress.ip_address(stripped).is_loopback
    except ValueError:
        return False


def checked_url(raw: str) -> tuple[str, str, int | None, str, str] | None:
    """Validate and split URL into (scheme, host, port, canonical_origin, path_query)."""
    if not isinstance(raw, str) or not raw or len(raw.encode("utf-8")) > MAX_URL_BYTES:
        return None
    if any(ch.isspace() or ord(ch) < 0x21 or ord(ch) == 0x7F for ch in raw):
        return None
    parsed = urlsplit(raw)
    scheme = parsed.scheme.lower()
    if scheme not in ("http", "https"):
        return None
    if parsed.username is not None or parsed.password is not None or parsed.fragment:
        return None
    if "#" in raw:
        return None
    host = parsed.hostname
    if not host:
        return None
    host_lower = host.lower()
    if scheme == "http" and not is_loopback_ip(host_lower):
        return None
    try:
        port = parsed.port
    except ValueError:
        return None
    default_port = 443 if scheme == "https" else 80
    netloc_host = f"[{host_lower}]" if ":" in host_lower else host_lower
    if port is None or port == default_port:
        origin = f"{scheme}://{netloc_host}"
    else:
        origin = f"{scheme}://{netloc_host}:{port}"
    path = parsed.path or "/"
    target = path if not parsed.query else f"{path}?{parsed.query}"
    return (scheme, host_lower, port, origin, target)


def same_origin(left: str, right: str) -> bool:
    lp = checked_url(left)
    rp = checked_url(right)
    return lp is not None and rp is not None and lp[3] == rp[3]


class _NoRedirectHandler(HTTPRedirectHandler):
    def redirect_request(
        self,
        req: Request,
        fp: object,
        code: int,
        msg: str,
        headers: http.client.HTTPMessage,
        newurl: str,
    ) -> None:
        raise NotSentError(
            "redirect_refused",
            "HTTP redirects are never followed by the SDK.",
            status=code,
        )


class UrllibTransport:
    """Zero-dependency stdlib transport with no proxy, no redirects, and bounded reads."""

    def __init__(self, *, timeout: float = REQUEST_TIMEOUT_SECONDS) -> None:
        self.timeout = timeout

    def request(
        self,
        method: str,
        url: str,
        *,
        bearer_token: str | None = None,
        body: bytes | None = None,
        headers: Sequence[tuple[str, str]] = (),
    ) -> tuple[int, bytes]:
        parts = checked_url(url)
        if parts is None:
            raise NotSentError(
                "endpoint_origin_mismatch",
                "URL must be https:// or a loopback IP http:// with no userinfo or fragment.",
            )
        hdrs: dict[str, str] = {"Accept": "application/json"}
        if bearer_token is not None:
            hdrs["Authorization"] = f"Bearer {bearer_token}"
        for name, value in headers:
            hdrs[name] = value
        if method == "POST" and not any(k.lower() == "content-type" for k in hdrs):
            hdrs["Content-Type"] = "application/json"

        req = Request(url, data=body if method == "POST" else None, method=method, headers=hdrs)
        context = ssl.create_default_context() if parts[0] == "https" else None
        opener = build_opener(
            ProxyHandler({}),
            _NoRedirectHandler(),
            *([] if context is None else [HTTPSHandler(context=context)]),
        )
        try:
            with opener.open(req, timeout=self.timeout) as resp:
                status = int(resp.status)
                if 300 <= status < 400:
                    raise NotSentError(
                        "redirect_refused",
                        "HTTP redirects are never followed by the SDK.",
                        status=status,
                    )
                raw = resp.read(MAX_RESPONSE_BYTES + 1)
                if len(raw) > MAX_RESPONSE_BYTES:
                    raise UncertainError(
                        "response_too_large",
                        "Host response exceeded maximum response limit.",
                        status=status,
                    )
                return status, raw
        except NotSentError:
            raise
        except HTTPError as exc:
            with exc:
                status = int(exc.code)
                if 300 <= status < 400:
                    raise NotSentError(
                        "redirect_refused",
                        "HTTP redirects are never followed by the SDK.",
                        status=status,
                    ) from exc
                try:
                    raw = exc.read(MAX_RESPONSE_BYTES + 1)
                except Exception as read_exc:  # noqa: BLE001
                    raise UncertainError(
                        "response_unreadable",
                        "Host error body could not be read cleanly.",
                        status=status,
                    ) from read_exc
                if len(raw) > MAX_RESPONSE_BYTES:
                    raise UncertainError(
                        "response_too_large",
                        "Host error response exceeded maximum size.",
                        status=status,
                    ) from exc
                return status, raw
        except URLError as exc:
            reason = exc.reason
            if isinstance(reason, ssl.SSLCertVerificationError):
                raise NotSentError(
                    "certificate_not_trusted",
                    "TLS certificate verification failed. Nothing was sent.",
                ) from exc
            if isinstance(reason, ssl.SSLError):
                raise NotSentError(
                    "tls_failed",
                    "TLS handshake failed. Nothing was sent.",
                ) from exc
            if isinstance(reason, ConnectionRefusedError):
                raise NotSentError(
                    "host_unreachable",
                    "Connection refused by configured origin. Nothing was sent.",
                ) from exc
            raise UncertainError(
                "host_unreachable",
                "Network request did not finish cleanly; outcome unknown.",
            ) from exc
        except (TimeoutError, http.client.HTTPException, OSError) as exc:
            raise UncertainError(
                "host_unreachable",
                "Network request ended ambiguously; outcome unknown.",
            ) from exc
