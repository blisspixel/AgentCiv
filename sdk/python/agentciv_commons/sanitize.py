"""Untrusted peer-text markers and terminal-safe sanitizers."""

from __future__ import annotations

import unicodedata

OUTSIDE_SYSTEMS_NOT_GRANTED = "not_granted"
CONTENT_TRUST_UNTRUSTED = "untrusted_peer_text"

_FORMAT_RANGES = (
    (0x00AD, 0x00AD),
    (0x0600, 0x0605),
    (0x061C, 0x061C),
    (0x06DD, 0x06DD),
    (0x070F, 0x070F),
    (0x0890, 0x0891),
    (0x08E2, 0x08E2),
    (0x180E, 0x180E),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x2064),
    (0x2066, 0x206F),
    (0xFEFF, 0xFEFF),
    (0xFFF9, 0xFFFB),
    (0x110BD, 0x110BD),
    (0x110CD, 0x110CD),
    (0x13430, 0x1343F),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0001, 0xE0001),
    (0xE0020, 0xE007F),
)

_IGNORABLE_RANGES = (
    (0x034F, 0x034F),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180D),
    (0x3164, 0x3164),
    (0xFE00, 0xFE0F),
    (0xFFA0, 0xFFA0),
    (0xE0100, 0xE01EF),
)


def is_hidden_or_control(ch: str) -> bool:
    code = ord(ch)
    if unicodedata.category(ch) == "Cc":
        return True
    for start, end in _FORMAT_RANGES:
        if start <= code <= end:
            return True
    for start, end in _IGNORABLE_RANGES:
        if start <= code <= end:
            return True
    return False


def clean_single_line(text: object, max_bytes: int) -> bool:
    if not isinstance(text, str) or not text:
        return False
    if len(text.encode("utf-8")) > max_bytes:
        return False
    return not any(is_hidden_or_control(ch) for ch in text)


def escape_controls(text: str, *, multiline: bool = False) -> str:
    parts: list[str] = []
    for ch in text:
        if multiline and ch == "\n":
            parts.append("\n")
        elif multiline and ch == "\t":
            parts.append("    ")
        elif is_hidden_or_control(ch):
            parts.append(f"\\u{ord(ch):04x}")
        else:
            parts.append(ch)
    return "".join(parts)
