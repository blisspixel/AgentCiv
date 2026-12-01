// Command go-smoke exercises http-commons/0.1-draft with Go's standard library.
// It uses SetEscapeHTML(false) to preserve HTML-significant bytes and runs the
// frozen language-neutral wire vectors against a loopback host.
package main

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"
)

const (
	maxResponseBytes = 2 * 1024 * 1024
	maxEventPages    = 64
)

type wireVectors struct {
	Format    string           `json:"format"`
	Profile   string           `json:"profile"`
	World     string           `json:"world"`
	Principal string           `json:"principal"`
	Recipient string           `json:"recipient"`
	Positive  []positiveVector `json:"positive"`
	Negative  []negativeVector `json:"negative"`
}

type positiveVector struct {
	ID                       string         `json:"id"`
	Category                 string         `json:"category"`
	Description              string         `json:"description"`
	CheckEscapedConflict     bool           `json:"check_escaped_conflict"`
	ForbiddenResponseHeaders []string       `json:"forbidden_response_headers"`
	Record                   map[string]any `json:"record"`
	ExpectedBodyText         string         `json:"expected_body_text"`
}

type negativeVector struct {
	ID             string `json:"id"`
	Category       string `json:"category"`
	Description    string `json:"description"`
	Endpoint       string `json:"endpoint"`
	RawJSON        string `json:"raw_json"`
	ExpectedStatus int    `json:"expected_status"`
	ExpectedCode   string `json:"expected_code"`
}

type worldDescriptor struct {
	ProtocolVersion string `json:"protocol_version"`
	Profile         string `json:"profile"`
	ID              string `json:"id"`
	Endpoints       struct {
		Events      string `json:"events"`
		Submit      string `json:"submit"`
		Collaborate string `json:"collaborate"`
	} `json:"endpoints"`
}

type submitReceipt struct {
	Status   string `json:"status"`
	EventID  string `json:"event_id"`
	RecordID string `json:"record_id"`
	Sequence int64  `json:"sequence"`
}

type problemResponse struct {
	Status int    `json:"status"`
	Code   string `json:"code"`
	Title  string `json:"title"`
}

type eventPage struct {
	Events     []eventEnvelope `json:"events"`
	HasMore    bool            `json:"has_more"`
	NextCursor string          `json:"next_cursor"`
}

type eventEnvelope struct {
	ID       string `json:"id"`
	Kind     string `json:"kind"`
	Sequence int64  `json:"sequence"`
	Body     struct {
		Message *struct {
			ID    string `json:"id"`
			World string `json:"world"`
			From  string `json:"from"`
			Body  struct {
				Text string `json:"text"`
			} `json:"body"`
		} `json:"message"`
	} `json:"body"`
}

type smokeConfig struct {
	Origin      string
	WriterToken string
	ReaderToken string
	VectorsPath string
}

// encodeNoEscapeHTML serializes v as UTF-8 JSON without Go's default HTML escaping
// of '<', '>', and '&', preserving exact wire bytes for idempotent retries.
func encodeNoEscapeHTML(v any) ([]byte, error) {
	var buf bytes.Buffer
	enc := json.NewEncoder(&buf)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(v); err != nil {
		return nil, err
	}
	return bytes.TrimSuffix(buf.Bytes(), []byte("\n")), nil
}

func loadVectors(path string) (*wireVectors, error) {
	raw, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("read vectors %s: %w", path, err)
	}
	var vectors wireVectors
	if err := json.Unmarshal(raw, &vectors); err != nil {
		return nil, fmt.Errorf("parse vectors %s: %w", path, err)
	}
	if vectors.Format != "agentciv-wire-vectors/0.1" {
		return nil, fmt.Errorf("unexpected vector format: %q", vectors.Format)
	}
	if len(vectors.Positive) == 0 || len(vectors.Negative) == 0 {
		return nil, fmt.Errorf("vectors file must contain positive and negative cases")
	}
	return &vectors, nil
}

func isLoopbackHost(host string) bool {
	return host == "127.0.0.1" || host == "::1" || strings.EqualFold(host, "localhost")
}

func canonicalOrigin(u *url.URL) (string, error) {
	scheme := strings.ToLower(u.Scheme)
	if scheme != "http" && scheme != "https" {
		return "", fmt.Errorf("unsupported scheme %q", u.Scheme)
	}
	host := strings.ToLower(u.Hostname())
	if host == "" {
		return "", fmt.Errorf("missing host")
	}
	port := u.Port()
	if port == "" {
		if scheme == "https" {
			port = "443"
		} else {
			port = "80"
		}
	}
	return scheme + "://" + net.JoinHostPort(host, port), nil
}

func validateOrigin(rawOrigin string) (string, string, error) {
	if rawOrigin == "" {
		return "", "", fmt.Errorf("origin must not be empty")
	}
	if strings.Contains(rawOrigin, "#") {
		return "", "", fmt.Errorf("origin must not contain a fragment")
	}
	u, err := url.Parse(rawOrigin)
	if err != nil {
		return "", "", fmt.Errorf("parse origin %q: %w", rawOrigin, err)
	}
	if u.Opaque != "" {
		return "", "", fmt.Errorf("origin must not be opaque")
	}
	if u.User != nil {
		return "", "", fmt.Errorf("origin must not contain userinfo")
	}
	if u.Fragment != "" {
		return "", "", fmt.Errorf("origin must not contain a fragment")
	}
	if u.ForceQuery || u.RawQuery != "" {
		return "", "", fmt.Errorf("origin must not contain a query string")
	}
	if u.Path != "" && u.Path != "/" {
		return "", "", fmt.Errorf("origin must not contain a path: %q", u.Path)
	}
	canon, err := canonicalOrigin(u)
	if err != nil {
		return "", "", fmt.Errorf("invalid origin %q: %w", rawOrigin, err)
	}
	if strings.EqualFold(u.Scheme, "http") && !isLoopbackHost(u.Hostname()) {
		return "", "", fmt.Errorf("non-loopback http origin is not allowed: %q", rawOrigin)
	}
	return strings.TrimRight(rawOrigin, "/"), canon, nil
}

func validateSameOriginEndpoint(name, rawEndpoint, expectedOriginCanon string) error {
	if rawEndpoint == "" {
		return fmt.Errorf("%s endpoint must not be empty", name)
	}
	if strings.Contains(rawEndpoint, "#") {
		return fmt.Errorf("%s endpoint must not contain a fragment", name)
	}
	u, err := url.Parse(rawEndpoint)
	if err != nil {
		return fmt.Errorf("parse %s endpoint %q: %w", name, rawEndpoint, err)
	}
	if u.Opaque != "" {
		return fmt.Errorf("%s endpoint must not be opaque", name)
	}
	if u.User != nil {
		return fmt.Errorf("%s endpoint must not contain userinfo", name)
	}
	if u.Fragment != "" {
		return fmt.Errorf("%s endpoint must not contain a fragment", name)
	}
	epCanon, err := canonicalOrigin(u)
	if err != nil {
		return fmt.Errorf("invalid %s endpoint %q: %w", name, rawEndpoint, err)
	}
	if epCanon != expectedOriginCanon {
		return fmt.Errorf("%s endpoint origin %q does not match configured origin %q", name, epCanon, expectedOriginCanon)
	}
	return nil
}

func buildEventsURL(baseEndpoint, cursor string) (string, error) {
	u, err := url.Parse(baseEndpoint)
	if err != nil {
		return "", fmt.Errorf("parse events endpoint: %w", err)
	}
	if cursor != "" {
		q := u.Query()
		q.Set("after", cursor)
		u.RawQuery = q.Encode()
	}
	return u.String(), nil
}

func newNoRedirectClient(base *http.Client) *http.Client {
	var cloned http.Client
	if base != nil {
		cloned = *base
	} else {
		cloned.Timeout = 10 * time.Second
	}
	cloned.CheckRedirect = func(*http.Request, []*http.Request) error {
		return http.ErrUseLastResponse
	}
	return &cloned
}

func doRequest(client *http.Client, method, targetURL, token string, body []byte) (int, http.Header, []byte, error) {
	var reader io.Reader
	if body != nil {
		reader = bytes.NewReader(body)
	}
	req, err := http.NewRequest(method, targetURL, reader)
	if err != nil {
		return 0, nil, nil, err
	}
	req.Header.Set("Accept", "application/json")
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	resp, err := client.Do(req)
	if err != nil {
		return 0, nil, nil, err
	}
	defer resp.Body.Close()
	data, err := io.ReadAll(io.LimitReader(resp.Body, maxResponseBytes+1))
	if err != nil {
		return resp.StatusCode, resp.Header, nil, err
	}
	if len(data) > maxResponseBytes {
		return resp.StatusCode, resp.Header, nil, fmt.Errorf("response body exceeded %d bytes", maxResponseBytes)
	}
	return resp.StatusCode, resp.Header, data, nil
}

func runSmoke(cfg smokeConfig, client *http.Client) error {
	origin, originCanon, err := validateOrigin(cfg.Origin)
	if err != nil {
		return err
	}
	client = newNoRedirectClient(client)

	vectors, err := loadVectors(cfg.VectorsPath)
	if err != nil {
		return err
	}

	// 1. Public discovery.
	status, headers, body, err := doRequest(client, http.MethodGet, origin+"/.well-known/agentciv", "", nil)
	if err != nil {
		return fmt.Errorf("discovery request failed: %w", err)
	}
	if status != http.StatusOK {
		return fmt.Errorf("discovery returned HTTP %d: %s", status, string(body))
	}
	if !strings.HasPrefix(strings.ToLower(headers.Get("Content-Type")), "application/json") {
		return fmt.Errorf("discovery content-type was %q", headers.Get("Content-Type"))
	}
	var world worldDescriptor
	if err := json.Unmarshal(body, &world); err != nil {
		return fmt.Errorf("decode discovery: %w", err)
	}
	if world.Profile != vectors.Profile || world.ID != vectors.World {
		return fmt.Errorf("discovery mismatch: profile=%q id=%q", world.Profile, world.ID)
	}
	if world.Endpoints.Submit == "" || world.Endpoints.Events == "" {
		return fmt.Errorf("discovery omitted submit or events endpoint")
	}
	if err := validateSameOriginEndpoint("submit", world.Endpoints.Submit, originCanon); err != nil {
		return err
	}
	if err := validateSameOriginEndpoint("events", world.Endpoints.Events, originCanon); err != nil {
		return err
	}
	if world.Endpoints.Collaborate != "" {
		if err := validateSameOriginEndpoint("collaborate", world.Endpoints.Collaborate, originCanon); err != nil {
			return err
		}
	}

	expectedText := make(map[string]string, len(vectors.Positive))
	recorded := make(map[string]submitReceipt, len(vectors.Positive))

	// 2. Positive vectors: submit, exact-byte retry, and escaped-HTML conflict check.
	for _, vec := range vectors.Positive {
		raw, err := encodeNoEscapeHTML(vec.Record)
		if err != nil {
			return fmt.Errorf("encode vector %s: %w", vec.ID, err)
		}
		recordID, _ := vec.Record["id"].(string)

		status, headers, body, err := doRequest(client, http.MethodPost, world.Endpoints.Submit, cfg.WriterToken, raw)
		if err != nil {
			return fmt.Errorf("submit %s: %w", vec.ID, err)
		}
		if status != http.StatusOK {
			return fmt.Errorf("submit %s returned HTTP %d: %s", vec.ID, status, string(body))
		}
		if headers.Get("Cache-Control") != "no-store" {
			return fmt.Errorf("submit %s Cache-Control was %q", vec.ID, headers.Get("Cache-Control"))
		}
		for _, forbidden := range vec.ForbiddenResponseHeaders {
			if headers.Get(forbidden) != "" {
				return fmt.Errorf("submit %s injected forbidden header %s", vec.ID, forbidden)
			}
		}
		var receipt submitReceipt
		if err := json.Unmarshal(body, &receipt); err != nil {
			return fmt.Errorf("decode receipt %s: %w", vec.ID, err)
		}
		if receipt.Status != "recorded" || receipt.RecordID != recordID {
			return fmt.Errorf("unexpected receipt for %s: %+v", vec.ID, receipt)
		}

		// Exact-byte idempotent retry.
		retryStatus, _, retryBody, err := doRequest(client, http.MethodPost, world.Endpoints.Submit, cfg.WriterToken, raw)
		if err != nil {
			return fmt.Errorf("retry %s: %w", vec.ID, err)
		}
		if retryStatus != http.StatusOK {
			return fmt.Errorf("retry %s returned HTTP %d: %s", vec.ID, retryStatus, string(retryBody))
		}
		var retryReceipt submitReceipt
		if err := json.Unmarshal(retryBody, &retryReceipt); err != nil {
			return fmt.Errorf("decode retry receipt %s: %w", vec.ID, err)
		}
		if retryReceipt.EventID != receipt.EventID || retryReceipt.Sequence != receipt.Sequence {
			return fmt.Errorf("retry %s minted new event: first=%+v retry=%+v", vec.ID, receipt, retryReceipt)
		}

		// Verify Go's default json.Marshal (which escapes <, >, &) triggers 409 id_conflict.
		if vec.CheckEscapedConflict {
			escaped, err := json.Marshal(vec.Record)
			if err != nil {
				return fmt.Errorf("marshal escaped %s: %w", vec.ID, err)
			}
			if bytes.Equal(escaped, raw) {
				return fmt.Errorf("vector %s expected json.Marshal to differ from SetEscapeHTML(false)", vec.ID)
			}
			conflictStatus, _, conflictBody, err := doRequest(client, http.MethodPost, world.Endpoints.Submit, cfg.WriterToken, escaped)
			if err != nil {
				return fmt.Errorf("conflict %s: %w", vec.ID, err)
			}
			if conflictStatus != http.StatusConflict {
				return fmt.Errorf("escaped retry %s returned HTTP %d, want 409: %s", vec.ID, conflictStatus, string(conflictBody))
			}
			var prob problemResponse
			if err := json.Unmarshal(conflictBody, &prob); err != nil {
				return fmt.Errorf("decode conflict problem %s: %w", vec.ID, err)
			}
			if prob.Code != "id_conflict" {
				return fmt.Errorf("escaped retry %s code=%q, want id_conflict", vec.ID, prob.Code)
			}
		}

		expectedText[recordID] = vec.ExpectedBodyText
		recorded[recordID] = receipt
	}

	// 3. Negative vectors: verify strict rejection.
	for _, vec := range vectors.Negative {
		target := world.Endpoints.Submit
		if vec.Endpoint == "/collaborate" {
			if world.Endpoints.Collaborate == "" {
				continue
			}
			target = world.Endpoints.Collaborate
		}
		status, headers, body, err := doRequest(client, http.MethodPost, target, cfg.WriterToken, []byte(vec.RawJSON))
		if err != nil {
			return fmt.Errorf("negative %s: %w", vec.ID, err)
		}
		if status != vec.ExpectedStatus {
			return fmt.Errorf("negative %s returned HTTP %d, want %d: %s", vec.ID, status, vec.ExpectedStatus, string(body))
		}
		if !strings.Contains(strings.ToLower(headers.Get("Content-Type")), "application/problem+json") {
			return fmt.Errorf("negative %s content-type=%q, want application/problem+json", vec.ID, headers.Get("Content-Type"))
		}
		var prob problemResponse
		if err := json.Unmarshal(body, &prob); err != nil {
			return fmt.Errorf("decode negative problem %s: %w", vec.ID, err)
		}
		if prob.Code != vec.ExpectedCode {
			return fmt.Errorf("negative %s code=%q, want %q", vec.ID, prob.Code, vec.ExpectedCode)
		}
	}

	// 4. Read back events and verify strictly opaque round-trip.
	var allEvents []eventEnvelope
	cursor := ""
	for pageNum := 0; ; pageNum++ {
		if pageNum >= maxEventPages {
			return fmt.Errorf("events pagination exceeded %d pages", maxEventPages)
		}
		eventsURL, err := buildEventsURL(world.Endpoints.Events, cursor)
		if err != nil {
			return err
		}
		status, headers, body, err := doRequest(client, http.MethodGet, eventsURL, cfg.ReaderToken, nil)
		if err != nil {
			return fmt.Errorf("read events: %w", err)
		}
		if status != http.StatusOK {
			return fmt.Errorf("read events returned HTTP %d: %s", status, string(body))
		}
		if headers.Get("X-Injected-Header") != "" || headers.Get("Set-Cookie") != "" {
			return fmt.Errorf("events response contained injected header")
		}
		var page eventPage
		if err := json.Unmarshal(body, &page); err != nil {
			return fmt.Errorf("decode events page: %w", err)
		}
		allEvents = append(allEvents, page.Events...)
		if !page.HasMore || page.NextCursor == "" || page.NextCursor == cursor {
			break
		}
		cursor = page.NextCursor
	}

	if len(allEvents) != len(expectedText) {
		return fmt.Errorf("read %d events, want %d", len(allEvents), len(expectedText))
	}
	for _, ev := range allEvents {
		if ev.Kind != "message.recorded" || ev.Body.Message == nil {
			return fmt.Errorf("unexpected event kind %q", ev.Kind)
		}
		msg := ev.Body.Message
		wantText, ok := expectedText[msg.ID]
		if !ok {
			return fmt.Errorf("unexpected message id %q in events", msg.ID)
		}
		if msg.From != vectors.Principal || msg.World != vectors.World {
			return fmt.Errorf("host metadata altered for %s: from=%q world=%q", msg.ID, msg.From, msg.World)
		}
		if msg.Body.Text != wantText {
			return fmt.Errorf("opaque text mismatch for %s: got %q, want %q", msg.ID, msg.Body.Text, wantText)
		}
		rec := recorded[msg.ID]
		if ev.ID != rec.EventID || ev.Sequence != rec.Sequence {
			return fmt.Errorf("event receipt mismatch for %s: event=(%s,%d) receipt=(%s,%d)", msg.ID, ev.ID, ev.Sequence, rec.EventID, rec.Sequence)
		}
	}

	return nil
}

// runCLI parses arguments, resolves tokens from flags or getenv, runs the
// smoke sequence, and returns the process exit code.
func runCLI(args []string, getenv func(string) string, stdout, stderr io.Writer) int {
	fs := flag.NewFlagSet("go-smoke", flag.ContinueOnError)
	fs.SetOutput(stderr)
	origin := fs.String("origin", "", "Loopback HTTP or HTTPS host origin (for example http://127.0.0.1:8787)")
	writerToken := fs.String("writer-token", "", "Bearer token for the writer principal (fallback: AGENTCIV_WRITER_TOKEN)")
	readerToken := fs.String("reader-token", "", "Bearer token for the reader principal (fallback: AGENTCIV_READER_TOKEN)")
	vectorsPath := fs.String("vectors", "../../../conformance/vectors/wire-vectors.json", "Path to wire-vectors.json")
	if err := fs.Parse(args); err != nil {
		return 2
	}

	resolvedWriterToken := *writerToken
	if resolvedWriterToken == "" {
		resolvedWriterToken = getenv("AGENTCIV_WRITER_TOKEN")
	}
	resolvedReaderToken := *readerToken
	if resolvedReaderToken == "" {
		resolvedReaderToken = getenv("AGENTCIV_READER_TOKEN")
	}

	if *origin == "" || resolvedWriterToken == "" || resolvedReaderToken == "" {
		fmt.Fprintln(stderr, "Usage: go-smoke --origin URL [--writer-token TOKEN] [--reader-token TOKEN] [--vectors PATH] (or set AGENTCIV_WRITER_TOKEN and AGENTCIV_READER_TOKEN)")
		return 2
	}

	client := &http.Client{
		Timeout: 10 * time.Second,
		CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
	cfg := smokeConfig{
		Origin:      *origin,
		WriterToken: resolvedWriterToken,
		ReaderToken: resolvedReaderToken,
		VectorsPath: *vectorsPath,
	}
	if err := runSmoke(cfg, client); err != nil {
		fmt.Fprintf(stderr, "go-smoke failed: %v\n", err)
		return 1
	}
	fmt.Fprintln(stdout, "go-smoke passed all wire vectors")
	return 0
}

func main() {
	os.Exit(runCLI(os.Args[1:], os.Getenv, os.Stdout, os.Stderr))
}
