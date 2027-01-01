"""A receiver's in-memory rendition receipts for one reviewed turn (#836).

No renderer, transport or host authority. Only the reader can initiate a request.
The caller supplies the current authorized projection again at every boundary.
Supply None on loss of text access or when that check cannot be completed.
"""

from __future__ import annotations

from dataclasses import dataclass
from hashlib import sha256
import re
import secrets

FORMAT = "agentciv-turn-presentation/0.1-example"
MAX_PNG = 16 * 1024 * 1024
_NEXT = {
    "requested": ("ready", "failed", "rejected"),
    "ready": ("started", "failed", "rejected"),
    "started": ("ended", "failed"),
}


@dataclass(frozen=True, slots=True)
class Turn:
    """Local facts from the current authorized view, never a peer's grant claim.

    Use a new binding when the viewer, sender or either grant changes, even
    when a display name or principal string is reused. Never put a token here.
    """

    world: str
    room: str
    terms_revision: str
    event: str
    turn: str
    revision: str
    author: str
    viewer: str
    audience: tuple[str, ...]
    binding: str
    text: str
    caption: str
    display_label: str | None = None
    simulated_role: str | None = None


@dataclass(frozen=True, slots=True)
class Portrait:
    """An independently reviewed original PNG offer. No renderer instructions."""

    reviewed_for: Turn
    attachment_event: str
    content_sha256: str
    size: int
    locale: str
    origin: str
    rights: str


@dataclass(frozen=True, slots=True)
class Review:
    turn: Turn
    choice: str
    portrait: Portrait | None = None
    attachments: bool = False


def _event(value: str) -> bool:
    return type(value) is str and re.fullmatch("event:[0-9a-f]{32}", value) is not None


def _id(value: str) -> bool:
    # Conservative local subset, never an admission rule for Commons.
    return (type(value) is str and len(value) <= 160
            and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*(?::[A-Za-z0-9._-]+)*", value) is not None)


def _text(value: str) -> bool:
    if type(value) is not str or len(value) > 1_048_576:
        return False
    try:
        return len(value.encode()) <= 1_048_576
    except UnicodeError:
        return False


def _visible(turn: Turn) -> bool:
    if type(turn) is not Turn or not _event(turn.event):
        return False
    if type(turn.room) is not str or not re.fullmatch("room:[a-f0-9]{16,32}", turn.room):
        return False
    if not all(_id(item) for item in (turn.world, turn.author, turn.viewer, turn.turn,
                                      turn.revision, turn.terms_revision, turn.binding)):
        return False
    # Board Post.audience() includes the author first, then recipients once
    # in recorded order. Do not sort, coerce or repair an untrusted scope.
    names = turn.audience
    return (
        type(names) is tuple and 1 <= len(names) <= 128 and all(_id(name) for name in names)
        and names[0] == turn.author and len(set(names)) == len(names) and turn.viewer in names
        and _text(turn.text) and _text(turn.caption)
        and all(label is None or _text(label) for label in (turn.display_label, turn.simulated_role))
    )


def _availability(review: Review) -> str:
    if type(review) is not Review or not _visible(review.turn):
        return "unavailable"
    if type(review.choice) is not str:
        return "invalid"
    if review.choice in ("text_only", "declined", "removed"):
        return review.choice
    if review.choice != "chosen" or review.attachments is not True:
        return "unsupported"
    image = review.portrait
    if type(image) is not Portrait or not _visible(image.reviewed_for) or image.reviewed_for != review.turn:
        return "unbound"
    if (type(image.origin) is not str or type(image.rights) is not str
            or image.origin != "participant_original" or image.rights != "display_to_audience"):
        return "unqualified"
    if (not _event(image.attachment_event)
            or review.turn.event == image.attachment_event
            or type(image.size) is not int or not 1 <= image.size <= MAX_PNG
            or type(image.content_sha256) is not str or not re.fullmatch("[0-9a-f]{64}", image.content_sha256)
            or type(image.locale) is not str or not re.fullmatch("[A-Za-z0-9-]{1,35}", image.locale)):
        return "invalid"
    return "available"


@dataclass(frozen=True, slots=True)
class Ticket:
    """Fresh attempt, including after interruption. This is never a grant."""

    attempt: str
    event: str
    turn: str
    revision: str
    text_sha256: str
    caption_sha256: str
    content_sha256: str


class Receiver:
    """One local request at a time. Retain no pixels or history of attempts."""

    def __init__(self) -> None:
        self._review: Review | None = None
        self._ticket: Ticket | None = None
        self.status = "idle"

    def _finish(self, status: str) -> None:
        self._review = None
        self._ticket = None
        self.status = status

    def stop(self) -> None:
        """Also call synchronously on leave, disconnect or loss of authorization."""
        if self._ticket is not None:
            self._finish("interrupted")

    def refresh(self, current: Review | None) -> None:
        # Validate before equality. For example, True compares equal to 1.
        if current is None or _availability(current) != "available" or self._review != current:
            self.stop()

    def request(self, current: Review) -> Ticket:
        """Explicit local opt-in after fresh review, never a receipt from a peer."""
        self.refresh(current)
        if self._ticket is not None or _availability(current) != "available" or current.portrait is None:
            raise ValueError("request_unavailable")
        turn = current.turn
        ticket = Ticket(
            secrets.token_hex(16), turn.event, turn.turn, turn.revision,
            sha256(turn.text.encode()).hexdigest(), sha256(turn.caption.encode()).hexdigest(),
            current.portrait.content_sha256,
        )
        self._review, self._ticket, self.status = current, ticket, "requested"
        return ticket

    def receipt(
        self, current: Review | None, ticket: Ticket, status: str, *, content: bytes | None = None,
    ) -> bool:
        """Check a local callback. Only ready can carry already obtained bytes."""
        self.refresh(current)
        if (current is None or self._ticket is None or type(ticket) is not Ticket
                or not all(type(field) is str for field in (
                    ticket.attempt, ticket.event, ticket.turn, ticket.revision, ticket.text_sha256,
                    ticket.caption_sha256, ticket.content_sha256))
                or self._ticket != ticket or type(status) is not str or status not in _NEXT[self.status]):
            return False
        if status == "ready":
            image = current.portrait
            if (image is None or type(content) is not bytes or len(content) != image.size
                    or sha256(content).hexdigest() != ticket.content_sha256):
                self._finish("rejected")
                return False
        elif content is not None:
            return False
        if status in _NEXT:
            self.status = status
        else:
            self._finish(status)
        return True


def project(current: Review | None) -> dict[str, object]:
    """Read-only. Never substitute generated prose or use a cached turn."""
    if type(current) is not Review or not _visible(current.turn):
        return {"format": FORMAT, "access": "unavailable"}
    turn = current.turn
    status = _availability(current)
    view: dict[str, object] = {
        "format": FORMAT, "event": turn.event, "turn": turn.turn, "author": turn.author,
        "display_label": turn.display_label, "simulated_role": turn.simulated_role,
        "text": turn.text, "caption": turn.caption, "presentation": status,
    }
    if status == "available" and current.portrait is not None:
        image = current.portrait
        view.update(origin=image.origin, rights=image.rights, locale=image.locale,
                    model="none", qualification="reviewed_metadata_only", media_type="image/png")
    return view
