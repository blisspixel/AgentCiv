package main

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
)

var wireVectorsPath = filepath.Join("..", "..", "..", "conformance", "vectors", "wire-vectors.json")

// fakeResponse is one mock host response that a fault may rewrite before it is sent.
type fakeResponse struct {
	status int
	header http.Header
	body   []byte
}

// faultContext tells a fault which request it is seeing.
type faultContext struct {
	method string
	path   string
	body   []byte
	// retry is true when the same submit bytes were already answered with 200.
	retry bool
}

type fault func(ctx faultContext, resp *fakeResponse)

// newFaultHost runs the conforming mock host behind a wrapper that rewrites
// responses, so each test injects one host misbehavior into a real HTTP exchange.
func newFaultHost(t *testing.T, world string, inject fault) *httptest.Server {
	t.Helper()
	inner := newMockHost(t, world, "token-writer", "token-reader")
	t.Cleanup(inner.Close)
	var (
		mu       sync.Mutex
		accepted = make(map[string]bool)
	)
	var outer *httptest.Server
	outer = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		reqBody, _ := io.ReadAll(r.Body)
		r.Body = io.NopCloser(bytes.NewReader(reqBody))
		rec := httptest.NewRecorder()
		inner.Config.Handler.ServeHTTP(rec, r)
		resp := &fakeResponse{
			status: rec.Code,
			header: rec.Header().Clone(),
			body:   bytes.ReplaceAll(rec.Body.Bytes(), []byte(inner.URL), []byte(outer.URL)),
		}
		ctx := faultContext{method: r.Method, path: r.URL.Path, body: reqBody}
		if r.URL.Path == "/submit" && rec.Code == http.StatusOK {
			mu.Lock()
			ctx.retry = accepted[string(reqBody)]
			accepted[string(reqBody)] = true
			mu.Unlock()
		}
		inject(ctx, resp)
		for key, values := range resp.header {
			for _, value := range values {
				w.Header().Add(key, value)
			}
		}
		w.WriteHeader(resp.status)
		_, _ = w.Write(resp.body)
	}))
	t.Cleanup(outer.Close)
	return outer
}

func mutateJSON(t *testing.T, resp *fakeResponse, edit func(map[string]any)) {
	t.Helper()
	var doc map[string]any
	if err := json.Unmarshal(resp.body, &doc); err != nil {
		t.Fatalf("mock response was not a JSON object: %v", err)
	}
	edit(doc)
	raw, err := encodeNoEscapeHTML(doc)
	if err != nil {
		t.Fatalf("re-encode mock response: %v", err)
	}
	resp.body = raw
}

func firstEventMessage(doc map[string]any) map[string]any {
	events := doc["events"].([]any)
	return events[0].(map[string]any)["body"].(map[string]any)["message"].(map[string]any)
}

func TestRunSmokeRejectsMisbehavingHosts(t *testing.T) {
	vectors, err := loadVectors(wireVectorsPath)
	if err != nil {
		t.Fatalf("loadVectors: %v", err)
	}
	isDiscovery := func(ctx faultContext) bool { return ctx.path == "/.well-known/agentciv" }
	isFirstSubmit := func(ctx faultContext, resp *fakeResponse) bool {
		return ctx.path == "/submit" && resp.status == http.StatusOK && !ctx.retry
	}
	isNegative := func(ctx faultContext, resp *fakeResponse) bool {
		return ctx.method == http.MethodPost && resp.status >= 400 && resp.status != http.StatusConflict
	}
	isEvents := func(ctx faultContext) bool { return ctx.path == "/events" }

	cases := []struct {
		name   string
		want   string
		inject func(t *testing.T) fault
	}{
		{"discovery status", "discovery returned HTTP 500", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isDiscovery(ctx) {
					resp.status = http.StatusInternalServerError
				}
			}
		}},
		{"discovery content type", "discovery content-type", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isDiscovery(ctx) {
					resp.header.Set("Content-Type", "text/html")
				}
			}
		}},
		{"discovery body", "decode discovery", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isDiscovery(ctx) {
					resp.body = []byte("{")
				}
			}
		}},
		{"discovery world", "discovery mismatch", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isDiscovery(ctx) {
					mutateJSON(t, resp, func(doc map[string]any) { doc["id"] = "civ:other" })
				}
			}
		}},
		{"discovery endpoints", "omitted submit or events", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isDiscovery(ctx) {
					mutateJSON(t, resp, func(doc map[string]any) {
						delete(doc["endpoints"].(map[string]any), "submit")
					})
				}
			}
		}},
		{"submit status", "returned HTTP 503", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isFirstSubmit(ctx, resp) {
					resp.status = http.StatusServiceUnavailable
				}
			}
		}},
		{"submit cache control", "Cache-Control was", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isFirstSubmit(ctx, resp) {
					resp.header.Del("Cache-Control")
				}
			}
		}},
		{"submit injected header", "injected forbidden header", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isFirstSubmit(ctx, resp) {
					resp.header.Set("Set-Cookie", "session=1")
				}
			}
		}},
		{"submit receipt body", "decode receipt", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isFirstSubmit(ctx, resp) {
					resp.body = []byte("[")
				}
			}
		}},
		{"submit receipt status", "unexpected receipt", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isFirstSubmit(ctx, resp) {
					mutateJSON(t, resp, func(doc map[string]any) { doc["status"] = "queued" })
				}
			}
		}},
		{"retry status", "retry", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if ctx.retry {
					resp.status = http.StatusConflict
				}
			}
		}},
		{"retry body", "decode retry receipt", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if ctx.retry {
					resp.body = []byte("nope")
				}
			}
		}},
		{"retry mints new event", "minted new event", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if ctx.retry {
					mutateJSON(t, resp, func(doc map[string]any) { doc["event_id"] = "event:other" })
				}
			}
		}},
		{"escaped retry accepted", "want 409", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if resp.status == http.StatusConflict {
					resp.status = http.StatusOK
				}
			}
		}},
		{"escaped retry body", "decode conflict problem", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if resp.status == http.StatusConflict {
					resp.body = []byte("x")
				}
			}
		}},
		{"escaped retry code", "want id_conflict", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if resp.status == http.StatusConflict {
					mutateJSON(t, resp, func(doc map[string]any) { doc["code"] = "other" })
				}
			}
		}},
		{"negative status", "negative", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isNegative(ctx, resp) {
					resp.status = http.StatusTeapot
				}
			}
		}},
		{"negative content type", "want application/problem+json", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isNegative(ctx, resp) {
					resp.header.Set("Content-Type", "application/json")
				}
			}
		}},
		{"negative body", "decode negative problem", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isNegative(ctx, resp) {
					resp.body = []byte("x")
				}
			}
		}},
		{"negative code", "code=\"other\"", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isNegative(ctx, resp) {
					mutateJSON(t, resp, func(doc map[string]any) { doc["code"] = "other" })
				}
			}
		}},
		{"events status", "read events returned HTTP 500", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isEvents(ctx) {
					resp.status = http.StatusInternalServerError
				}
			}
		}},
		{"events injected header", "injected header", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isEvents(ctx) {
					resp.header.Set("X-Injected-Header", "1")
				}
			}
		}},
		{"events body", "decode events page", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isEvents(ctx) {
					resp.body = []byte("{")
				}
			}
		}},
		{"events dropped", "want 7", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isEvents(ctx) {
					mutateJSON(t, resp, func(doc map[string]any) {
						doc["events"] = doc["events"].([]any)[1:]
					})
				}
			}
		}},
		{"events kind", "unexpected event kind", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isEvents(ctx) {
					mutateJSON(t, resp, func(doc map[string]any) {
						doc["events"].([]any)[0].(map[string]any)["kind"] = "message.removed"
					})
				}
			}
		}},
		{"events unknown id", "unexpected message id", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isEvents(ctx) {
					mutateJSON(t, resp, func(doc map[string]any) { firstEventMessage(doc)["id"] = "msg:unknown" })
				}
			}
		}},
		{"events sender altered", "host metadata altered", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isEvents(ctx) {
					mutateJSON(t, resp, func(doc map[string]any) { firstEventMessage(doc)["from"] = "agent:someone-else" })
				}
			}
		}},
		{"events text altered", "opaque text mismatch", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isEvents(ctx) {
					mutateJSON(t, resp, func(doc map[string]any) {
						firstEventMessage(doc)["body"] = map[string]any{"text": "sanitized"}
					})
				}
			}
		}},
		{"events receipt mismatch", "event receipt mismatch", func(t *testing.T) fault {
			return func(ctx faultContext, resp *fakeResponse) {
				if isEvents(ctx) {
					mutateJSON(t, resp, func(doc map[string]any) {
						doc["events"].([]any)[0].(map[string]any)["sequence"] = 999
					})
				}
			}
		}},
	}
	if len(vectors.Positive) != 7 {
		t.Fatalf("events dropped case expects 7 positive vectors, found %d", len(vectors.Positive))
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			server := newFaultHost(t, vectors.World, tc.inject(t))
			err := runSmoke(smokeConfig{
				Origin:      server.URL,
				WriterToken: "token-writer",
				ReaderToken: "token-reader",
				VectorsPath: wireVectorsPath,
			}, server.Client())
			if err == nil {
				t.Fatalf("runSmoke accepted a host fault, want error containing %q", tc.want)
			}
			if !strings.Contains(err.Error(), tc.want) {
				t.Fatalf("runSmoke error %q does not contain %q", err, tc.want)
			}
		})
	}
}

func TestRunSmokePassesThroughConformingFaultHost(t *testing.T) {
	vectors, err := loadVectors(wireVectorsPath)
	if err != nil {
		t.Fatalf("loadVectors: %v", err)
	}
	server := newFaultHost(t, vectors.World, func(faultContext, *fakeResponse) {})
	err = runSmoke(smokeConfig{
		Origin:      server.URL,
		WriterToken: "token-writer",
		ReaderToken: "token-reader",
		VectorsPath: wireVectorsPath,
	}, server.Client())
	if err != nil {
		t.Fatalf("unmodified wrapper must pass, got %v", err)
	}
}

func TestRunSmokeReportsUnreachableHostAndBadInputs(t *testing.T) {
	closed := httptest.NewServer(http.NotFoundHandler())
	closedURL := closed.URL
	closed.Close()
	err := runSmoke(smokeConfig{Origin: closedURL, VectorsPath: wireVectorsPath}, nil)
	if err == nil || !strings.Contains(err.Error(), "discovery request failed") {
		t.Fatalf("want discovery request failure, got %v", err)
	}
	err = runSmoke(smokeConfig{Origin: "ftp://127.0.0.1", VectorsPath: wireVectorsPath}, nil)
	if err == nil {
		t.Fatalf("runSmoke accepted a non-HTTP origin")
	}
	err = runSmoke(smokeConfig{Origin: "http://127.0.0.1:1", VectorsPath: filepath.Join(t.TempDir(), "missing.json")}, nil)
	if err == nil || !strings.Contains(err.Error(), "read vectors") {
		t.Fatalf("want vector read error, got %v", err)
	}
}

func TestLoadVectorsRejectsMalformedFiles(t *testing.T) {
	dir := t.TempDir()
	cases := map[string]string{
		"bad-json":     "{",
		"wrong-format": `{"format":"other","positive":[{}],"negative":[{}]}`,
		"no-positive":  `{"format":"agentciv-wire-vectors/0.1","positive":[],"negative":[{}]}`,
		"no-negative":  `{"format":"agentciv-wire-vectors/0.1","positive":[{}],"negative":[]}`,
	}
	wants := map[string]string{
		"bad-json":     "parse vectors",
		"wrong-format": "unexpected vector format",
		"no-positive":  "positive and negative",
		"no-negative":  "positive and negative",
	}
	for name, body := range cases {
		path := filepath.Join(dir, name+".json")
		if err := os.WriteFile(path, []byte(body), 0o600); err != nil {
			t.Fatal(err)
		}
		if _, err := loadVectors(path); err == nil || !strings.Contains(err.Error(), wants[name]) {
			t.Fatalf("%s: want error containing %q, got %v", name, wants[name], err)
		}
	}
}

func TestRunCLI(t *testing.T) {
	vectors, err := loadVectors(wireVectorsPath)
	if err != nil {
		t.Fatalf("loadVectors: %v", err)
	}
	noEnv := func(string) string { return "" }

	var stdout, stderr bytes.Buffer
	if code := runCLI([]string{"--unknown-flag"}, noEnv, &stdout, &stderr); code != 2 {
		t.Fatalf("unknown flag exit code %d, want 2", code)
	}
	stderr.Reset()
	if code := runCLI([]string{"--origin", "http://127.0.0.1:1"}, noEnv, &stdout, &stderr); code != 2 {
		t.Fatalf("missing tokens exit code %d, want 2", code)
	}
	if !strings.Contains(stderr.String(), "Usage: go-smoke") {
		t.Fatalf("missing usage text: %q", stderr.String())
	}

	server := newMockHost(t, vectors.World, "token-writer", "token-reader")
	defer server.Close()
	env := map[string]string{
		"AGENTCIV_WRITER_TOKEN": "token-writer",
		"AGENTCIV_READER_TOKEN": "token-reader",
	}
	stdout.Reset()
	stderr.Reset()
	code := runCLI([]string{"--origin", server.URL, "--vectors", wireVectorsPath},
		func(key string) string { return env[key] }, &stdout, &stderr)
	if code != 0 {
		t.Fatalf("environment tokens exit code %d, stderr %q", code, stderr.String())
	}
	if !strings.Contains(stdout.String(), "passed all wire vectors") {
		t.Fatalf("missing success line: %q", stdout.String())
	}

	stdout.Reset()
	stderr.Reset()
	code = runCLI([]string{
		"--origin", server.URL, "--vectors", wireVectorsPath,
		"--writer-token", "wrong", "--reader-token", "token-reader",
	}, noEnv, &stdout, &stderr)
	if code != 1 || !strings.Contains(stderr.String(), "go-smoke failed") {
		t.Fatalf("wrong token exit code %d, stderr %q", code, stderr.String())
	}
}
