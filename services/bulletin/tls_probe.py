"""Read-only TLS key exchange and certificate observation for one HTTPS host.

This runs a fixed, small set of `openssl s_client` handshakes (OpenSSL 3.5 or
later, which knows the X25519MLKEM768 hybrid group) and one GET of
`/cdn-cgi/trace`. It sends no credentials, no request bodies, and no writes.
It records what the server negotiated with this client at this moment. The
result describes the serving edge, which may change without a repository
commit; it is an observation, not a configuration or a guarantee.
"""
from __future__ import annotations

import argparse
from collections.abc import Callable, Sequence
from datetime import datetime, timezone
from http.client import HTTPException
import json
import os
from pathlib import Path
import re
import ssl
import subprocess
import sys
import tempfile
from typing import Any
from urllib.error import HTTPError, URLError
from urllib.request import HTTPRedirectHandler, Request, build_opener

RECORD_FORMAT = "agentciv-tls-observation/0.1"
CONTROL_AGENT = "AgentCivTlsProbe/0.1 (+https://github.com/blisspixel/AgentCiv)"
HYBRID_GROUP = "X25519MLKEM768"
# RFC 8446 Section 4.1.3: a ServerHello carrying this Random is a HelloRetryRequest.
HRR_RANDOM = "CF21AD74E59A6111BE1D8C021E65B891C2A211167ABB8C5E079E09E2C8A8339C"
# Only protocol facts are kept from the trace; ip, loc, uag, and similar
# fields describe the probing client and are never recorded.
TRACE_KEYS = ("tls", "kex", "http", "sni", "visit_scheme")
TIMEOUT_SECONDS = 15.0
TRACE_MAX_BYTES = 4096
MINIMUM_OPENSSL = (3, 5)
HOST_PATTERN = re.compile(r"^(?=.{1,253}$)([A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?)(\.[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?)+$")

Runner = Callable[[Sequence[str], float], tuple[int, str]]
Fetcher = Callable[[str, float], tuple[int, bytes]]

BRIEF_PROBES: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("default", ("-brief",)),
    ("hybrid_only", ("-tls1_3", "-groups", HYBRID_GROUP, "-brief")),
    ("classical_only", ("-tls1_3", "-groups", "X25519", "-brief")),
    ("p256_hybrid_only", ("-tls1_3", "-groups", "SecP256r1MLKEM768", "-brief")),
    ("tls1_2", ("-tls1_2", "-brief")),
)
# X25519 listed first means the first ClientHello carries only an X25519 key
# share; a server that prefers the hybrid group must answer with a HelloRetryRequest.
HRR_PROBE = ("-tls1_3", "-groups", f"X25519:{HYBRID_GROUP}", "-trace")


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req: Request, fp: Any, code: int, msg: str,
                         headers: Any, newurl: str) -> None:
        return None


def host_value(value: str) -> str:
    if not HOST_PATTERN.fullmatch(value):
        raise ValueError("host must be a DNS name without scheme, port, path, or credentials")
    return value.lower()


def run_command(argv: Sequence[str], timeout: float) -> tuple[int, str]:
    try:
        completed = subprocess.run(list(argv), stdin=subprocess.DEVNULL, capture_output=True,
                                   timeout=timeout, check=False)
    except FileNotFoundError:
        return 127, f"{argv[0]}: executable not found"
    except subprocess.TimeoutExpired:
        return 124, f"{argv[0]}: timed out after {timeout:g} seconds"
    output = completed.stdout + completed.stderr
    return completed.returncode, output.decode("utf-8", errors="replace")


def fetch_url(url: str, timeout: float) -> tuple[int, bytes]:
    opener = build_opener(NoRedirect())
    request = Request(url, headers={"User-Agent": CONTROL_AGENT, "Accept": "text/plain"}, method="GET")
    try:
        with opener.open(request, timeout=timeout) as response:
            body = response.read(TRACE_MAX_BYTES + 1)
            if len(body) > TRACE_MAX_BYTES:
                raise ValueError(f"trace response exceeded {TRACE_MAX_BYTES} byte limit")
            return int(response.status), body
    except HTTPError as error:
        with error:
            return int(error.code), b""


def parse_openssl_version(text: str) -> tuple[int, int] | None:
    match = re.match(r"OpenSSL (\d+)\.(\d+)", text.strip())
    if match is None:
        return None
    return int(match.group(1)), int(match.group(2))


def _line_value(text: str, prefix: str) -> str | None:
    for line in text.splitlines():
        if line.startswith(prefix):
            return line[len(prefix):].strip()
    return None


def negotiated_group(text: str) -> str | None:
    group = _line_value(text, "Negotiated TLS1.3 group:")
    if group is not None:
        return group
    temp_key = _line_value(text, "Peer Temp Key:") or _line_value(text, "Server Temp Key:")
    if temp_key is not None:
        return temp_key.split(",")[0].strip()
    return None


def parse_brief(returncode: int, text: str) -> dict[str, Any]:
    alert = re.search(r"SSL alert number (\d+)", text)
    verification = _line_value(text, "Verification:")
    verification_error = _line_value(text, "Verification error:")
    if verification is None and verification_error is not None:
        verification = f"error: {verification_error}"
    established = "CONNECTION ESTABLISHED" in text and returncode == 0 and verification_error is None
    return {
        "established": established,
        "protocol": _line_value(text, "Protocol version:"),
        "ciphersuite": _line_value(text, "Ciphersuite:"),
        "key_exchange_group": negotiated_group(text) if established else None,
        "peer_signature_type": _line_value(text, "Signature type:"),
        "verification": verification,
        "alert": int(alert.group(1)) if alert else None,
    }


def parse_handshake_trace(returncode: int, text: str) -> dict[str, Any]:
    hello_retry = False
    retry_group: str | None = None
    if "ServerHello," in text:
        first_server_hello = text.split("ServerHello,", 1)[1].split("Header:", 1)[0]
        randoms = re.findall(
            r"gmt_unix_time=0x([0-9A-Fa-f]{8})\s+random_bytes \(len=28\): ([0-9A-Fa-f]{56})",
            first_server_hello,
        )
        hello_retry = any((head + tail).upper() == HRR_RANDOM for head, tail in randoms)
        if hello_retry:
            match = re.search(r"NamedGroup: (\S+)", first_server_hello)
            retry_group = match.group(1) if match else None
    group = negotiated_group(text)
    established = returncode == 0 and group is not None
    return {
        "established": established,
        "client_hello_count": text.count("ClientHello,"),
        "hello_retry_request": hello_retry,
        "hello_retry_group": retry_group,
        "key_exchange_group": group if established else None,
    }


def parse_chain(text: str) -> list[dict[str, Any]]:
    chain: list[dict[str, Any]] = []
    for line in text.splitlines():
        head = re.match(r"^\s*(\d+) s:(.*)$", line)
        if head is not None:
            chain.append({"depth": int(head.group(1)), "subject": head.group(2).strip(),
                          "issuer": None, "public_key": None, "signature_algorithm": None})
            continue
        if not chain:
            continue
        stripped = line.strip()
        if stripped.startswith("i:"):
            chain[-1]["issuer"] = stripped[2:].strip()
        elif stripped.startswith("a:PKEY:"):
            key, _, sigalg = stripped[len("a:PKEY:"):].partition("; sigalg:")
            chain[-1]["public_key"] = key.strip()
            chain[-1]["signature_algorithm"] = sigalg.strip() or None
    return chain


def parse_cdn_trace(data: bytes) -> dict[str, str]:
    fields: dict[str, str] = {}
    for line in data.decode("utf-8", errors="replace").splitlines():
        key, sep, value = line.partition("=")
        if sep and key in TRACE_KEYS and key not in fields:
            fields[key] = value.strip()
    return fields


def summarize(record: dict[str, Any]) -> dict[str, Any]:
    probes = record["probes"]
    chain = record["certificate_chain"]
    leaf = chain[0] if chain else {}
    tls12 = probes["tls1_2"]
    return {
        "default_key_exchange_group": probes["default"]["key_exchange_group"],
        "default_is_hybrid_pq": probes["default"]["key_exchange_group"] == HYBRID_GROUP,
        "hybrid_only_client_accepted": probes["hybrid_only"]["key_exchange_group"] == HYBRID_GROUP,
        "classical_only_client_accepted": probes["classical_only"]["established"],
        "p256_hybrid_only_client_accepted": probes["p256_hybrid_only"]["established"],
        "hello_retry_request_for_hybrid": record["hello_retry"]["hello_retry_request"]
        and record["hello_retry"]["hello_retry_group"] == HYBRID_GROUP,
        "tls1_2_accepted": tls12["established"] and tls12["protocol"] == "TLSv1.2",
        "tls1_2_key_exchange_group": tls12["key_exchange_group"],
        "leaf_public_key": leaf.get("public_key"),
        "leaf_signature_algorithm": leaf.get("signature_algorithm"),
        "trace_kex": record["cdn_trace"].get("kex") if record["cdn_trace"] else None,
    }


def observe(host: str, port: int, run: Runner, fetch: Fetcher | None,
            now: Callable[[], datetime], family: str = "4") -> dict[str, Any]:
    host = host_value(host)
    if type(port) is not int or not 0 < port < 65536:
        raise ValueError("port must be an integer between 1 and 65535")
    code, version_text = run(["openssl", "version"], TIMEOUT_SECONDS)
    version = parse_openssl_version(version_text) if code == 0 else None
    record: dict[str, Any] = {
        "format": RECORD_FORMAT,
        "observed_at": now().astimezone(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z"),
        "host": host,
        "port": port,
        "address_family": family,
        "client": {"openssl": version_text.strip() if code == 0 else None, "python_ssl": ssl.OPENSSL_VERSION},
    }
    if version is None or version < MINIMUM_OPENSSL:
        record["skipped"] = "openssl 3.5 or later is required to offer the X25519MLKEM768 group"
        return record
    base = [
        "openssl",
        "s_client",
        "-connect",
        f"{host}:{port}",
        "-servername",
        host,
        "-verify_hostname",
        host,
        "-verify_return_error",
    ]
    if family in ("4", "6"):
        base.append(f"-{family}")
    record["probes"] = {name: parse_brief(*run([*base, *flags], TIMEOUT_SECONDS)) for name, flags in BRIEF_PROBES}
    record["hello_retry"] = parse_handshake_trace(*run([*base, *HRR_PROBE], TIMEOUT_SECONDS))
    record["certificate_chain"] = parse_chain(run(base, TIMEOUT_SECONDS)[1])
    record["cdn_trace"] = None
    if fetch is not None:
        try:
            status, body = fetch(f"https://{host}:{port}/cdn-cgi/trace", TIMEOUT_SECONDS)
        except (URLError, OSError, ValueError, HTTPException) as error:
            record["cdn_trace_error"] = type(error).__name__
        else:
            record["cdn_trace"] = parse_cdn_trace(body) if status == 200 else None
            if status != 200:
                record["cdn_trace_error"] = f"status {status}"
    record["summary"] = summarize(record)
    return record


def _write_output_atomic(path: Path, text: str) -> None:
    if path.is_symlink():
        raise ValueError(f"refusing to write through symlink output path: {path}")
    fd, tmp_name = tempfile.mkstemp(prefix=".tls-probe-", dir=str(path.parent))
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            fd = -1
            handle.write(text)
        os.replace(tmp_path, path)
    except BaseException:
        if fd >= 0:
            os.close(fd)
        tmp_path.unlink(missing_ok=True)
        raise


def main(argv: Sequence[str] | None = None, run: Runner = run_command, fetch: Fetcher = fetch_url,
         now: Callable[[], datetime] = lambda: datetime.now(timezone.utc)) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0] if __doc__ else None)
    parser.add_argument("--host", default="agentciv.io")
    parser.add_argument("--port", type=int, default=443)
    parser.add_argument("--family", choices=("4", "6", "any"), default="4",
                        help="address family for the handshakes; a host without working IPv6 waits for TCP timeouts under 'any'")
    parser.add_argument("--no-trace", action="store_true", help="skip the GET of /cdn-cgi/trace")
    parser.add_argument("--output", type=Path, help="also write the JSON record to this path")
    args = parser.parse_args(argv)
    try:
        host = host_value(args.host)
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    if not 0 < args.port < 65536:
        print("error: port must be between 1 and 65535", file=sys.stderr)
        return 1
    if args.output is not None and args.output.is_symlink():
        print(f"error: refusing to write through symlink output path: {args.output}", file=sys.stderr)
        return 1
    record = observe(host, args.port, run, None if args.no_trace else fetch, now, args.family)
    text = json.dumps(record, indent=2, sort_keys=True) + "\n"
    if args.output is not None:
        _write_output_atomic(args.output, text)
    sys.stdout.write(text)
    if "skipped" in record:
        print(f"skipped: {record['skipped']}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
