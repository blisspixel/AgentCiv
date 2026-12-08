"""Manifest-derived stdlib reads, refusal evidence, and strict probe bounds."""
from __future__ import annotations

from contextlib import redirect_stderr
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
from pathlib import Path
import shutil
import ssl
import subprocess
import sys
import tempfile
from threading import Thread
import unittest
from unittest.mock import patch
from urllib.error import URLError
from urllib.request import ProxyHandler, build_opener

from services.bulletin import probe_entry as probe


class ProbeTests(unittest.TestCase):
    def setUp(self) -> None:
        self.requests: list[tuple[str, str, str, str | None]] = []
        self.manifest = {"service": "agentciv.io/0.1-experimental", "interfaces": {
            "instructions": "/llms.txt", "info": "/api/board/info", "new_catalog": "/catalog.json"}}
        manifest = json.dumps(self.manifest).encode()
        self.responses: dict[str, tuple[int, bytes, dict[str, str]]] = {
            "/agent.json": (200, manifest, {}), "/": (200, manifest, {}),
            "/.well-known/agentciv-services": (200, manifest, {}),
            "/llms.txt": (200, b"# AgentCiv service instructions\nWelcome.\n", {}),
            "/api/board/info": (200, b'{"service":"web-bulletin/0.1-experimental"}', {}),
            "/robots.txt": (200, b"User-agent: *\nAllow: /\n", {}),
            "/catalog.json": (200, b'{"newly_advertised":true}', {}),
            probe.MISSING_PATH: (404, b"missing", {}),
        }
        self.block_default = False
        self.root_vary = "Accept"
        self.malformed_response: bytes | None = None
        owner = self

        class Handler(BaseHTTPRequestHandler):
            def respond(self, head: bool) -> None:
                agent = self.headers.get("User-Agent", "")
                owner.requests.append((self.command, self.path, agent, self.headers.get("Authorization")))
                if owner.malformed_response is not None:
                    self.connection.sendall(owner.malformed_response)
                    return
                if owner.block_default and agent.startswith("Python-urllib/"):
                    status, body, headers = 403, b"error code: 1010", {"Server": "cloudflare", "CF-Ray": "fixture"}
                else:
                    status, body, headers = owner.responses.get(self.path, (404, b"missing", {}))
                    accept = self.headers.get("Accept")
                    if self.path == "/" and accept in ("text/markdown", "text/plain"):
                        status, body, headers = 200, b"# AgentCiv service instructions\nWelcome.\n", {"Content-Type": accept + "; charset=utf-8", "Vary": owner.root_vary}
                self.send_response_only(status)
                for key, value in headers.items():
                    self.send_header(key, value)
                self.end_headers()
                if not head:
                    self.wfile.write(body)

            def do_GET(self) -> None:
                self.respond(False)

            def do_HEAD(self) -> None:
                self.respond(True)

            def log_message(self, format: str, *args: object) -> None:
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = Thread(target=lambda: self.server.serve_forever(poll_interval=0.01), daemon=True)
        self.thread.start()
        self.origin = f"http://127.0.0.1:{self.server.server_port}"
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.thread.join)
        self.addCleanup(self.server.shutdown)

    def test_newly_advertised_reads_both_identities_head_and_no_credentials(self) -> None:
        results = probe.probe(self.origin + "/")
        self.assertTrue(all(item.passed for item in results), results)
        self.assertEqual(len(results), len(self.requests))
        self.assertLessEqual(len(results), probe.MAX_REQUESTS)
        for client in ("python-default", "truthful-control"):
            rows = [item for item in results if item.client == client]
            self.assertEqual(len([item for item in rows if item.path == "/catalog.json"]), 1)
            self.assertEqual(len([item for item in rows if item.method == "HEAD"]), 3)
            self.assertEqual(len([item for item in rows if item.accept is not None]), 4)
            self.assertIn(probe.MISSING_PATH, [item.path for item in rows])
        default_agent = dict(build_opener().addheaders)["User-agent"]
        self.assertTrue(default_agent.startswith("Python-urllib/"))
        self.assertEqual({item.user_agent for item in results}, {default_agent, probe.CONTROL_AGENT})
        self.assertTrue(all(request[3] is None for request in self.requests))
        self.assertEqual({request[0] for request in self.requests}, {"GET", "HEAD"})

    def test_default_refusal_preserved_control_manifest_still_discovers_child(self) -> None:
        self.block_default = True
        results = probe.probe(self.origin)
        default = [item for item in results if item.client == "python-default"]
        self.assertTrue(all(item.status == 403 and not item.passed for item in default))
        self.assertIn("/catalog.json", [item.path for item in default])
        self.assertTrue(all(item.passed for item in results if item.client == "truthful-control"))
        self.assertEqual(default[0].body_text, "error code: 1010")
        self.assertEqual(default[0].headers, {"Server": "cloudflare", "CF-Ray": "fixture"})
        self.assertIsNotNone(default[0].body_sha256)

    def test_refused_child_fails_even_with_successful_manifest(self) -> None:
        self.responses["/catalog.json"] = (403, b"error code: 1010", {})
        children = [item for item in probe.probe(self.origin) if item.path == "/catalog.json"]
        self.assertEqual(len(children), 2)
        self.assertTrue(all(not item.passed and item.status == 403 for item in children))

    def test_redirect_never_followed_and_location_not_exported(self) -> None:
        self.responses["/catalog.json"] = (302, b"moved", {"Location": "https://example.invalid/secret"})
        results = probe.probe(self.origin)
        children = [item for item in results if item.path == "/catalog.json"]
        self.assertTrue(all(item.status == 302 and not item.passed for item in children))
        self.assertFalse(any("secret" in request[1] for request in self.requests))
        self.assertNotIn("secret", json.dumps([item.headers for item in results]))

    def test_malformed_external_and_oversized_descriptors_never_add_requests(self) -> None:
        cases = [b"not-json", b"[]", b'{"service":"wrong"}', b"x" * (probe.MAX_BYTES + 20)]
        for target in (
            "https://outside.invalid/x",
            "//outside.invalid/x",
            "/x#fragment",
            "/board/publish",
            "/theme?set=dark",
            "/x/../theme?set=dark",
            "/./theme",
            "/x/../board/publish",
            "/theme/",
            "/caf\u00e9",
            "/%2foutside",
            "/x\\other",
            "/x\n",
        ):
            cases.append(json.dumps({**self.manifest, "interfaces": {"bad": target}}).encode())
        cases.append(json.dumps({**self.manifest, "interfaces": {str(i): f"/item-{i}" for i in range(probe.MAX_INTERFACES + 1)}}).encode())
        cases.append(b'{"service":"agentciv.io/0.1-experimental","interfaces":{"a":"/a","a":"/b"}}')
        for raw in cases:
            with self.subTest(raw=raw[:80]):
                self.requests.clear()
                self.responses["/agent.json"] = (200, raw, {})
                results = probe.probe(self.origin)
                self.assertFalse(all(item.passed for item in results))
                self.assertTrue(all(request[1] in {*probe.PUBLIC_PATHS, "/agent.json"} for request in self.requests))
                self.assertLessEqual(len(self.requests), probe.MAX_REQUESTS)

    def test_body_limits_wrong_representation_and_unknown_path_block_are_failures(self) -> None:
        self.responses["/llms.txt"] = (200, b"x" * (probe.MAX_BYTES + 20), {})
        self.responses["/catalog.json"] = (200, b"<html>challenge</html>", {})
        self.responses[probe.MISSING_PATH] = (403, b"error code: 1010", {})
        results = probe.probe(self.origin)
        for item in results:
            if item.path == "/llms.txt":
                self.assertTrue(item.truncated)
                self.assertEqual(item.bytes_read, probe.MAX_BYTES + 1)
            if item.path in ("/llms.txt", "/catalog.json", probe.MISSING_PATH):
                self.assertFalse(item.passed)
        self.assertFalse(probe.expected_body("/agent.json", b"[]"))
        self.assertFalse(probe.expected_body("/catalog.json", b"\xff"))
        self.assertTrue(probe.expected_body("/llms.txt", b"# AgentCiv service instructions\r\n"))
        self.assertTrue(probe.expected_body("/report.md", b"# Report a concern\n\nDetails.\n"))
        self.assertFalse(probe.expected_body("/report.md", b"<html>wrong</html>"))

    def test_transport_deadline_and_malformed_http_fail_without_retry(self) -> None:
        with patch("urllib.request.OpenerDirector.open", side_effect=TimeoutError("fixture")) as opening:
            results = probe.probe(self.origin)
        self.assertEqual(opening.call_count, len(results))
        self.assertTrue(all(item.error == "TimeoutError" and not item.passed for item in results))
        with patch("services.bulletin.probe_entry.time.monotonic", side_effect=[0.0] + [121.0] * 64), \
            patch("urllib.request.OpenerDirector.open") as opening:
            results = probe.probe(self.origin)
        opening.assert_not_called()
        self.assertTrue(all(item.error == "probe_budget_exceeded" for item in results))
        self.malformed_response = b"invalid-http-status\r\n\r\n"
        results = probe.probe(self.origin)
        self.assertTrue(all(item.error == "BadStatusLine" and not item.passed for item in results))

    def test_cli_output_reserved_before_requests_and_failures_retained(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "probe.json"
            self.assertEqual(probe.main(["--origin", self.origin, "--output", str(path)]), 0)
            document = json.loads(path.read_bytes())
            self.assertTrue(document["passed"])
            count = len(self.requests)
            with self.assertRaises(FileExistsError):
                probe.main(["--origin", self.origin, "--output", str(path)])
            self.assertEqual(len(self.requests), count)
            self.block_default = True
            refused = Path(temporary) / "refused.json"
            self.assertEqual(probe.main(["--origin", self.origin, "--output", str(refused)]), 1)
            self.assertFalse(json.loads(refused.read_bytes())["passed"])

    def test_town_square_algorithms_and_self_checks_are_recorded_from_info(self) -> None:
        info = {"supported_algs": ["ed25519", "ml-dsa-65", "ed25519+ml-dsa-65"],
                "self_checks": {"ml-dsa-65": {"passed": True},
                                "ed25519+ml-dsa-65": {"passed": True, "ml_dsa_context_honored": True}}}
        interfaces: dict[str, str] = self.manifest["interfaces"]  # type: ignore[assignment]
        interfaces["town_square_info"] = "/v1/info"
        manifest = json.dumps(self.manifest).encode()
        self.responses["/agent.json"] = (200, manifest, {})
        self.responses["/v1/info"] = (200, json.dumps(info).encode(), {})
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "probe.json"
            self.assertEqual(probe.main(["--origin", self.origin, "--output", str(path)]), 0)
            recorded = json.loads(path.read_bytes())["town_square_algorithms"]
        self.assertEqual(recorded, [{"client": client, "status": 200, **info} for client in ("python-default", "truthful-control")])
        # Only GET reads of /v1/info were sent; nothing else was added.
        self.assertEqual({request[0] for request in self.requests if request[1] == "/v1/info"}, {"GET"})

    def test_town_square_algorithms_record_null_for_missing_or_malformed_fields(self) -> None:
        def observation(body: str, passed: bool = True, **fields: object) -> probe.Observation:
            values: dict[str, object] = {"path": "/v1/info", "client": "c", "user_agent": "a", "status": 200, "body_text": body, "passed": passed}
            values.update(fields)
            return probe.Observation(**values)  # type: ignore[arg-type]

        cases = [
            observation('{"supported_algs":["ed25519"]}'),
            observation('{"supported_algs":"ed25519","self_checks":[]}'),
            observation('{"supported_algs":[1]}'),
            observation(json.dumps({"supported_algs": ["a"] * 9})),
            observation("not json"),
            observation("[]"),
            observation("{}", passed=False, status=403),
            observation("{}", method="HEAD"),
            observation("{}", accept="text/plain"),
            observation("{}", path="/api/board/info"),
        ]
        self.assertEqual(probe.town_square_algorithms(cases), [
            {"client": "c", "status": 200, "supported_algs": ["ed25519"], "self_checks": None},
            {"client": "c", "status": 200, "supported_algs": None, "self_checks": None},
            {"client": "c", "status": 200, "supported_algs": None, "self_checks": None},
            {"client": "c", "status": 200, "supported_algs": None, "self_checks": None},
            {"client": "c", "status": 200, "supported_algs": None, "self_checks": None},
            {"client": "c", "status": 200, "supported_algs": None, "self_checks": None},
            {"client": "c", "status": 403, "supported_algs": None, "self_checks": None},
        ])

    def test_invalid_origins_fail_before_network_or_output(self) -> None:
        for value in (
            "http://agentciv.io",
            "https://a.invalid/path",
            "https://a.invalid?x=y",
            "https://a.invalid/#x",
            "https://u:p@a.invalid",
            "https://@a.invalid",
            "https://a.invalid:0",
            "https://a.invalid:99999",
            "https://a.invalid\r\n",
            "https://a\t.invalid",
            "https://a.invalid\\evil",
            "https://",
            "ftp://a.invalid",
        ):
            with self.subTest(value=value), self.assertRaises(ValueError):
                probe.origin_value(value)
        with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            probe.main([])

    def test_vary_token_matching_missing_content_type_truncated_404_and_budget_alignment(self) -> None:
        # 1. Vary: Accept-Encoding alone must NOT pass as Vary: Accept on GET or HEAD /.
        self.root_vary = "Accept-Encoding"
        results = probe.probe(self.origin)
        root_text = [r for r in results if r.path == "/" and r.accept == "text/plain"]
        self.assertEqual(len(root_text), 4)
        self.assertTrue(all(not r.passed for r in root_text), root_text)

        # 2. Multi-token Vary (Cookie, Accept) passes, while truncated 404 on /api/board/conversations/1 fails.
        self.root_vary = "Cookie, Accept"
        manifest = {
            "service": "agentciv.io/0.1-experimental",
            "interfaces": self.manifest["interfaces"],
            "conversation_read": {"probe_path": "/api/board/conversations/1"},
        }
        self.responses["/agent.json"] = (200, json.dumps(manifest).encode(), {})
        self.responses["/api/board/conversations/1"] = (
            404,
            b'{"code":"post_not_found"}' + b" " * (probe.MAX_BYTES + 10),
            {"Content-Type": "application/problem+json"},
        )
        results = probe.probe(self.origin)
        root_text = [r for r in results if r.path == "/" and r.accept == "text/plain"]
        self.assertEqual(len(root_text), 4)
        self.assertTrue(all(r.passed for r in root_text), root_text)
        conv = [r for r in results if r.path == "/api/board/conversations/1"]
        self.assertEqual(len(conv), 2)
        self.assertTrue(all(r.truncated and not r.passed for r in conv), conv)

        # 3. Budget invariant holds at MAX_PATHS (24 extra interfaces + 6 PUBLIC_PATHS = 30).
        self.assertEqual(probe.MAX_REQUESTS, 2 + 2 * (probe.MAX_PATHS + 5))
        many_interfaces = {f"i{i}": f"/extra-{i}.json" for i in range(probe.MAX_INTERFACES)}
        self.responses["/agent.json"] = (
            200,
            json.dumps({"service": "agentciv.io/0.1-experimental", "interfaces": many_interfaces}).encode(),
            {"Content-Type": "application/json"},
        )
        for path in many_interfaces.values():
            self.responses[path] = (200, b'{"ok":true}', {"Content-Type": "application/json"})
        full_results = probe.probe(self.origin)
        self.assertLessEqual(len(full_results), probe.MAX_REQUESTS)
        self.assertFalse(any(r.error == "probe_budget_exceeded" for r in full_results))

        # 4. Missing Content-Type header must NOT silently pass Accept: text/plain.
        class _NoContentType(BaseHTTPRequestHandler):
            def _send(self, head: bool) -> None:
                body = b"# AgentCiv service instructions\n"
                self.send_response(200)
                self.send_header("Vary", "Accept")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                if not head:
                    self.wfile.write(body)

            def do_GET(self) -> None:
                self._send(False)

            def do_HEAD(self) -> None:
                self._send(True)

            def log_message(self, format: str, *args: object) -> None:
                pass

        no_ct_srv = _QuietServer(("127.0.0.1", 0), _NoContentType)
        no_ct_thread = Thread(target=lambda: no_ct_srv.serve_forever(poll_interval=0.01), daemon=True)
        no_ct_thread.start()
        self.addCleanup(no_ct_srv.server_close)
        self.addCleanup(no_ct_thread.join)
        self.addCleanup(no_ct_srv.shutdown)
        no_ct_results = probe.probe(f"http://127.0.0.1:{no_ct_srv.server_port}")
        plain_checks = [r for r in no_ct_results if r.path == "/" and r.accept == "text/plain"]
        self.assertEqual(len(plain_checks), 4)
        self.assertTrue(all(not r.passed for r in plain_checks), plain_checks)


class _Stop(Exception):
    pass


class _Ok(BaseHTTPRequestHandler):
    def do_GET(self) -> None:
        self.send_response(200)
        self.send_header("Content-Length", "2")
        self.end_headers()
        self.wfile.write(b"ok")

    def log_message(self, format: str, *args: object) -> None:
        pass


class _QuietServer(ThreadingHTTPServer):
    def handle_error(self, request: object, client_address: object) -> None:
        pass


class TrustStoreTests(unittest.TestCase):
    """The probe builds one opener per request; plain HTTP must not load the TLS trust store.

    Since Python 3.12 a default `build_opener()` loads the system trust store
    when it is built. HTTPS must keep the stock urllib verification.
    """

    def serve(self, context: ssl.SSLContext | None = None) -> str:
        server = _QuietServer(("127.0.0.1", 0), _Ok)
        if context is not None:
            server.socket = context.wrap_socket(server.socket, server_side=True)
        thread = Thread(target=lambda: server.serve_forever(poll_interval=0.01), daemon=True)
        thread.start()
        self.addCleanup(server.server_close)
        self.addCleanup(thread.join)
        self.addCleanup(server.shutdown)
        return f"127.0.0.1:{server.server_port}"

    def test_plain_http_probe_never_loads_the_trust_store(self) -> None:
        origin = "http://" + self.serve()
        refused = AssertionError("the trust store was loaded for a plain http request")
        with patch.object(ssl.SSLContext, "load_default_certs", side_effect=refused) as load:
            results = probe.probe(origin)
        self.assertGreater(len(results), len(probe.PUBLIC_PATHS))
        self.assertTrue(all(item.error is None for item in results), results)
        load.assert_not_called()

    def test_every_probe_opener_defers_the_stock_https_handler(self) -> None:
        with patch.object(probe, "build_opener", side_effect=_Stop) as build:
            with self.assertRaises(_Stop):
                probe.probe("http://127.0.0.1:1")
        self.assertIn(probe.DeferredStockHTTPSHandler, build.call_args.args)

    def test_https_uses_one_stock_handler_built_on_first_use(self) -> None:
        probe._stock_https_handler.cache_clear()
        self.addCleanup(probe._stock_https_handler.cache_clear)
        https = "https://" + self.serve()
        opener = build_opener(ProxyHandler({}), probe.NoRedirect(), probe.DeferredStockHTTPSHandler)
        real = ssl.SSLContext.load_default_certs
        with patch.object(ssl.SSLContext, "load_default_certs", autospec=True, side_effect=real) as load:
            for _ in range(2):
                # The listener speaks plain HTTP, so the TLS handshake fails before any request is sent.
                with self.assertRaises(URLError):
                    opener.open(https + "/", timeout=5)
        self.assertEqual(probe._stock_https_handler.cache_info().misses, 1)
        # Python 3.11 builds a default context per connection; 3.12 and later build it with the handler.
        self.assertEqual(load.call_count, 1 if sys.version_info >= (3, 12) else 2)

    @unittest.skipUnless(shutil.which("openssl"), "openssl is needed to make a self-signed certificate")
    def test_https_refuses_an_untrusted_certificate(self) -> None:
        with tempfile.TemporaryDirectory(prefix="probe-tls-") as tmp:
            cert, key = Path(tmp) / "cert.pem", Path(tmp) / "key.pem"
            subprocess.run(
                [str(shutil.which("openssl")), "req", "-x509", "-newkey", "ec", "-pkeyopt",
                 "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", str(key), "-out", str(cert), "-days", "1",
                 "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"],
                check=True, capture_output=True, timeout=60,
            )
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            context.load_cert_chain(cert, key)
        https = "https://" + self.serve(context)
        opener = build_opener(ProxyHandler({}), probe.NoRedirect(), probe.DeferredStockHTTPSHandler)
        with self.assertRaises(URLError) as caught:
            opener.open(https + "/", timeout=5)
        self.assertIsInstance(caught.exception.reason, ssl.SSLCertVerificationError)


if __name__ == "__main__":
    unittest.main()
