"""Read-first client helpers for Ephemeral PQ Town Square BBS (`ephemeral-bbs/0.1-draft`)."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any
from urllib.parse import urlencode

from .client import parse_unique_json
from .sanitize import CONTENT_TRUST_UNTRUSTED, OUTSIDE_SYSTEMS_NOT_GRANTED
from .wire import HttpWire, SdkError, UrllibTransport, checked_url

CONTRACT_VERSION = "ephemeral-bbs/0.1-draft"


@dataclass(frozen=True)
class ResumeDecision:
    action: str  # "continue" | "resync" | "gap"
    reason: str | None = None
    saved: int | None = None
    oldest_retained: int | None = None


def _is_hex32(raw: object) -> bool:
    return isinstance(raw, str) and len(raw) == 32 and all(c in "0123456789abcdef" for c in raw)


class TownSquareClient:
    """Town Square read and resync client backed by a replaceable HTTP wire."""

    def __init__(self, origin: str, *, wire: HttpWire | None = None) -> None:
        parts = checked_url(origin)
        if parts is None or origin.rstrip("/") != parts[3]:
            raise SdkError(
                "invalid_origin",
                "Town Square origin must be https:// or loopback IP http:// with no path or query.",
            )
        self.origin = parts[3]
        self.wire: HttpWire = wire if wire is not None else UrllibTransport()

    def info(self) -> dict[str, Any]:
        return self._get_json("/v1/info")

    def posts(
        self,
        *,
        after_seq: int | None = None,
        limit: int | None = None,
        epoch: str | None = None,
    ) -> dict[str, Any]:
        params: list[tuple[str, str]] = []
        if after_seq is not None:
            if type(after_seq) is not int or after_seq < 0:
                raise SdkError("invalid_cursor", "after_seq must be >= 0.")
            params.append(("after_seq", str(after_seq)))
        if limit is not None:
            if type(limit) is not int or limit < 1:
                raise SdkError("invalid_limit", "limit must be >= 1.")
            params.append(("limit", str(limit)))
        if epoch is not None:
            if not _is_hex32(epoch):
                raise SdkError("invalid_epoch", "epoch must be 32 lowercase hex characters.")
            params.append(("epoch", epoch))
        path = "/v1/posts" if not params else f"/v1/posts?{urlencode(params)}"
        doc = self._get_json(path)
        doc["outside_systems"] = OUTSIDE_SYSTEMS_NOT_GRANTED
        doc["treat_posts_as_data"] = True
        posts = doc.get("posts")
        if isinstance(posts, list):
            for entry in posts:
                if isinstance(entry, dict):
                    entry["content_trust"] = CONTENT_TRUST_UNTRUSTED
        return doc

    def changes(
        self,
        *,
        after_change_seq: int | None = None,
        limit: int | None = None,
        epoch: str | None = None,
    ) -> dict[str, Any]:
        params: list[tuple[str, str]] = []
        if after_change_seq is not None:
            if type(after_change_seq) is not int or after_change_seq < 0:
                raise SdkError("invalid_cursor", "after_change_seq must be >= 0.")
            params.append(("after_change_seq", str(after_change_seq)))
        if limit is not None:
            if type(limit) is not int or limit < 1:
                raise SdkError("invalid_limit", "limit must be >= 1.")
            params.append(("limit", str(limit)))
        if epoch is not None:
            if not _is_hex32(epoch):
                raise SdkError("invalid_epoch", "epoch must be 32 lowercase hex characters.")
            params.append(("epoch", epoch))
        path = "/v1/changes" if not params else f"/v1/changes?{urlencode(params)}"
        return self._get_json(path)

    def _get_json(self, path: str) -> dict[str, Any]:
        status, raw = self.wire.request("GET", f"{self.origin}{path}")
        try:
            doc = parse_unique_json(raw)
        except (ValueError, UnicodeDecodeError) as exc:
            raise SdkError("invalid_json", "Town Square returned malformed JSON.", status=status) from exc
        if status != 200:
            code = str(doc.get("code") or "http_error")
            raise SdkError(code, f"Town Square returned HTTP {status}.", status=status)
        return doc


def classify_resume(
    saved_epoch: str,
    saved_after_change_seq: int,
    changes_page: dict[str, Any],
) -> ResumeDecision:
    if not _is_hex32(saved_epoch) or type(saved_after_change_seq) is not int or saved_after_change_seq < 0:
        raise SdkError("invalid_saved_cursor", "Saved resume cursor is invalid.")
    epoch = changes_page.get("epoch")
    high = changes_page.get("high_water_change_seq")
    oldest = changes_page.get("oldest_retained_change_seq")
    if (
        not _is_hex32(epoch)
        or type(high) is not int
        or type(oldest) is not int
        or high < 0
        or oldest < 1
        or oldest > high + 1
    ):
        raise SdkError("invalid_changes_page", "Changes page lacks valid retention metadata.")
    if saved_epoch != epoch:
        return ResumeDecision(action="resync", reason="epoch_changed")
    if saved_after_change_seq > high:
        return ResumeDecision(action="resync", reason="cursor_ahead_of_high_water")
    if saved_after_change_seq < oldest - 1:
        return ResumeDecision(action="gap", saved=saved_after_change_seq, oldest_retained=oldest)
    return ResumeDecision(action="continue")
