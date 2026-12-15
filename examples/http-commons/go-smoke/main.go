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
	"mime"
	"net"
	"net/http"
	"net/url"
	"os"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"
)

const (
	maxResponseBytes = 2 * 1024 * 1024
	maxVectorBytes   = 2 * 1024 * 1024
	maxEventPages    = 64
	defaultTimeout   = 10 * time.Second
	maxSnippetBytes  = 256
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

// checkStrictJSONValue validates unique object keys and rejects trailing tokens.
func checkStrictJSONValue(dec *json.Decoder, depth int) error {
	if depth > 64 {
		return fmt.Errorf("JSON nesting exceeded limit")
	}
	tok, err := dec.Token()
	if err != nil {
		return err
	}
	delim, ok := tok.(json.Delim)
	if !ok {
		return nil
	}
	switch delim {
	case '{':
		seen := make(map[string]struct{})
		for dec.More() {
			keyTok, err := dec.Token()
			if err != nil {
				return err
			}
			key, ok := keyTok.(string)
			if !ok {
				return fmt.Errorf("expected string key")
			}
			if key != strings.ToLower(key) {
				return fmt.Errorf("non-lowercase JSON member %q", key)
			}
			if _, exists := seen[key]; exists {
				return fmt.Errorf("duplicate JSON key %q", key)
			}
			seen[key] = struct{}{}
			if err := checkStrictJSONValue(dec, depth+1); err != nil {
				return err
			}
		}
		_, err := dec.Token()
		return err
	case '[':
		for dec.More() {
			if err := checkStrictJSONValue(dec, depth+1); err != nil {
				return err
			}
		}
		_, err := dec.Token()
		return err
	}
	return nil
}

// decodeStrictJSONObject enforces valid UTF-8, a non-null JSON object, no
// duplicate keys, and exact-case member matching (no Go case-folding).
func decodeStrictJSONObject(raw []byte, dst any) error {
	if !utf8.Valid(raw) {
		return fmt.Errorf("response is not valid UTF-8")
	}
	trimmed := bytes.TrimSpace(raw)
	if len(trimmed) == 0 || trimmed[0] != '{' {
		return fmt.Errorf("expected JSON object")
	}
	dec := json.NewDecoder(bytes.NewReader(trimmed))
	dec.UseNumber()
	if err := checkStrictJSONValue(dec, 0); err != nil {
		return err
	}
	if err := dec.Decode(&struct{}{}); err != io.EOF {
		return fmt.Errorf("trailing JSON tokens")
	}
	return json.Unmarshal(trimmed, dst)
}

func safeText(text string, secrets ...string) string {
	return safeBodySnippet([]byte(text), secrets...)
}

func safeBodySnippet(body []byte, secrets ...string) string {
	text := string(body)
	for _, secret := range secrets {
		if secret == "" {
			continue
		}
		text = strings.ReplaceAll(text, secret, "[redacted]")
		if quoted, err := json.Marshal(secret); err == nil && len(quoted) >= 2 {
			escaped := string(quoted[1 : len(quoted)-1])
			if escaped != "" && escaped != secret {
				text = strings.ReplaceAll(text, escaped, "[redacted]")
			}
		}
	}
	if len(text) > maxSnippetBytes {
		cut := maxSnippetBytes
		for cut > 0 && !utf8.RuneStart(text[cut]) {
			cut--
		}
		text = text[:cut] + "...(truncated)"
	}
	return fmt.Sprintf("%q", text)
}

func checkMediaType(headers http.Header, want string, secrets ...string) error {
	values := headers.Values("Content-Type")
	if len(values) != 1 {
		return fmt.Errorf("expected single content-type header, got %d", len(values))
	}
	raw := values[0]
	mediaType, _, err := mime.ParseMediaType(raw)
	if err != nil {
		return fmt.Errorf("invalid content-type %s", safeText(raw, secrets...))
	}
	if !strings.EqualFold(mediaType, want) {
		return fmt.Errorf("content-type was %s, want %s", safeText(raw, secrets...), want)
	}
	return nil
}

func headerHasNoStore(header string) bool {
	quoted := false
	escaped := false
	start := 0
	for i := 0; i < len(header); i++ {
		ch := header[i]
		if escaped {
			escaped = false
			continue
		}
		switch {
		case ch == '\\' && quoted:
			escaped = true
		case ch == '"':
			quoted = !quoted
		case ch == ',' && !quoted:
			if strings.EqualFold(strings.TrimSpace(header[start:i]), "no-store") {
				return true
			}
			start = i + 1
		}
	}
	return !quoted && strings.EqualFold(strings.TrimSpace(header[start:]), "no-store")
}

func hasNoStoreCacheControl(headers http.Header) bool {
	for _, headerVal := range headers.Values("Cache-Control") {
		if headerHasNoStore(headerVal) {
			return true
		}
	}
	return false
}

func hasForbiddenHeader(headers http.Header, names []string) (string, bool) {
	for _, name := range names {
		if len(headers.Values(name)) > 0 {
			return name, true
		}
	}
	return "", false
}

func loadVectors(path string) (*wireVectors, error) {
	f, err := os.Open(path)
	if err != nil {
		return nil, fmt.Errorf("read vectors %s: %w", path, err)
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil {
		return nil, fmt.Errorf("stat vectors %s: %w", path, err)
	}
	if !info.Mode().IsRegular() {
		return nil, fmt.Errorf("vectors path %s must be a regular file", path)
	}
	raw, err := io.ReadAll(io.LimitReader(f, maxVectorBytes+1))
	if err != nil {
		return nil, fmt.Errorf("read vectors %s: %w", path, err)
	}
	if len(raw) > maxVectorBytes {
		return nil, fmt.Errorf("vectors file %s exceeded %d bytes", path, maxVectorBytes)
	}
	var vectors wireVectors
	if err := decodeStrictJSONObject(raw, &vectors); err != nil {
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

func hasEmptyPortSuffix(u *url.URL) bool {
	h := u.Host
	if strings.HasPrefix(h, "[") {
		idx := strings.LastIndex(h, "]")
		return idx >= 0 && idx+1 < len(h) && h[idx+1:] == ":"
	}
	return strings.HasSuffix(h, ":")
}

func canonicalOrigin(u *url.URL) (string, string, error) {
	scheme := strings.ToLower(u.Scheme)
	if scheme != "http" && scheme != "https" {
		return "", "", fmt.Errorf("unsupported scheme %q", u.Scheme)
	}
	if hasEmptyPortSuffix(u) {
		return "", "", fmt.Errorf("dangling empty port in host %q", u.Host)
	}
	if strings.Contains(u.Host, "%") {
		return "", "", fmt.Errorf("IPv6 zone identifier is not allowed in host %q", u.Host)
	}
	host := strings.ToLower(u.Hostname())
	if host == "" {
		return "", "", fmt.Errorf("missing host")
	}
	port := u.Port()
	if port != "" {
		if len(port) > 5 || port[0] == '0' {
			return "", "", fmt.Errorf("non-canonical port %q", port)
		}
		portNum, err := strconv.Atoi(port)
		if err != nil || portNum < 1 || portNum > 65535 {
			return "", "", fmt.Errorf("port out of range %q", port)
		}
	}
	canonPort := port
	if canonPort == "" {
		if scheme == "https" {
			canonPort = "443"
		} else {
			canonPort = "80"
		}
	}
	canon := scheme + "://" + net.JoinHostPort(host, canonPort)
	var normalizedHost string
	if port != "" {
		normalizedHost = net.JoinHostPort(host, port)
	} else if strings.Contains(host, ":") {
		normalizedHost = "[" + host + "]"
	} else {
		normalizedHost = host
	}
	return scheme + "://" + normalizedHost, canon, nil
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
	normalized, canon, err := canonicalOrigin(u)
	if err != nil {
		return "", "", fmt.Errorf("invalid origin %q: %w", rawOrigin, err)
	}
	if strings.EqualFold(u.Scheme, "http") && !isLoopbackHost(u.Hostname()) {
		return "", "", fmt.Errorf("non-loopback http origin is not allowed: %q", rawOrigin)
	}
	return normalized, canon, nil
}

func validateSameOriginEndpoint(name, rawEndpoint, expectedOriginCanon string) (string, error) {
	if rawEndpoint == "" {
		return "", fmt.Errorf("%s endpoint must not be empty", name)
	}
	if strings.Contains(rawEndpoint, "#") {
		return "", fmt.Errorf("%s endpoint must not contain a fragment", name)
	}
	u, err := url.Parse(rawEndpoint)
	if err != nil {
		return "", fmt.Errorf("parse %s endpoint %q: %w", name, rawEndpoint, err)
	}
	if u.Opaque != "" {
		return "", fmt.Errorf("%s endpoint must not be opaque", name)
	}
	if u.User != nil {
		return "", fmt.Errorf("%s endpoint must not contain userinfo", name)
	}
	if u.Fragment != "" {
		return "", fmt.Errorf("%s endpoint must not contain a fragment", name)
	}
	normalizedOrigin, epCanon, err := canonicalOrigin(u)
	if err != nil {
		return "", fmt.Errorf("invalid %s endpoint %q: %w", name, rawEndpoint, err)
	}
	if epCanon != expectedOriginCanon {
		return "", fmt.Errorf("%s endpoint origin %q does not match configured origin %q", name, epCanon, expectedOriginCanon)
	}
	u.Scheme = strings.ToLower(u.Scheme)
	u.Host = strings.TrimPrefix(normalizedOrigin, u.Scheme+"://")
	return u.String(), nil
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
	}
	if cloned.Timeout <= 0 {
		cloned.Timeout = defaultTimeout
	}
	if cloned.Transport == nil {
		if dt, ok := http.DefaultTransport.(*http.Transport); ok {
			tr := dt.Clone()
			tr.Proxy = nil
			cloned.Transport = tr
		} else {
			cloned.Transport = &http.Transport{Proxy: nil}
		}
	} else if tr, ok := cloned.Transport.(*http.Transport); ok {
		trClone := tr.Clone()
		trClone.Proxy = nil
		cloned.Transport = trClone
	}
	cloned.Jar = nil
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
	secrets := []string{cfg.WriterToken, cfg.ReaderToken}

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
		return fmt.Errorf("discovery returned HTTP %d: %s", status, safeBodySnippet(body, secrets...))
	}
	if err := checkMediaType(headers, "application/json", secrets...); err != nil {
		return fmt.Errorf("discovery %w", err)
	}
	var world worldDescriptor
	if err := decodeStrictJSONObject(body, &world); err != nil {
		return fmt.Errorf("decode discovery: %w", err)
	}
	if world.Profile != vectors.Profile || world.ID != vectors.World {
		return fmt.Errorf("discovery mismatch: profile=%s id=%s", safeText(world.Profile, secrets...), safeText(world.ID, secrets...))
	}
	if world.Endpoints.Submit == "" || world.Endpoints.Events == "" {
		return fmt.Errorf("discovery omitted submit or events endpoint")
	}
	submitEndpoint, err := validateSameOriginEndpoint("submit", world.Endpoints.Submit, originCanon)
	if err != nil {
		return err
	}
	eventsEndpoint, err := validateSameOriginEndpoint("events", world.Endpoints.Events, originCanon)
	if err != nil {
		return err
	}
	var collaborateEndpoint string
	if world.Endpoints.Collaborate != "" {
		collaborateEndpoint, err = validateSameOriginEndpoint("collaborate", world.Endpoints.Collaborate, originCanon)
		if err != nil {
			return err
		}
	}

	expectedText := make(map[string]string, len(vectors.Positive))
	recorded := make(map[string]submitReceipt, len(vectors.Positive))
	allForbiddenHeaders := []string{"X-Injected-Header", "Set-Cookie"}
	forbiddenSet := map[string]struct{}{"X-Injected-Header": {}, "Set-Cookie": {}}

	// 2. Positive vectors: submit, exact-byte retry, and escaped-HTML conflict check.
	for _, vec := range vectors.Positive {
		for _, h := range vec.ForbiddenResponseHeaders {
			if _, ok := forbiddenSet[h]; !ok {
				forbiddenSet[h] = struct{}{}
				allForbiddenHeaders = append(allForbiddenHeaders, h)
			}
		}
		raw, err := encodeNoEscapeHTML(vec.Record)
		if err != nil {
			return fmt.Errorf("encode vector %s: %w", vec.ID, err)
		}
		recordID, _ := vec.Record["id"].(string)

		status, headers, body, err := doRequest(client, http.MethodPost, submitEndpoint, cfg.WriterToken, raw)
		if err != nil {
			return fmt.Errorf("submit %s: %w", vec.ID, err)
		}
		if status != http.StatusOK {
			return fmt.Errorf("submit %s returned HTTP %d: %s", vec.ID, status, safeBodySnippet(body, secrets...))
		}
		if err := checkMediaType(headers, "application/json", secrets...); err != nil {
			return fmt.Errorf("submit %s %w", vec.ID, err)
		}
		if !hasNoStoreCacheControl(headers) {
			return fmt.Errorf("submit %s Cache-Control was %s", vec.ID, safeText(headers.Get("Cache-Control"), secrets...))
		}
		if bad, found := hasForbiddenHeader(headers, vec.ForbiddenResponseHeaders); found {
			return fmt.Errorf("submit %s injected forbidden header %s", vec.ID, bad)
		}
		var receipt submitReceipt
		if err := decodeStrictJSONObject(body, &receipt); err != nil {
			return fmt.Errorf("decode receipt %s: %w", vec.ID, err)
		}
		if receipt.Status != "recorded" || receipt.RecordID != recordID {
			return fmt.Errorf("unexpected receipt for %s: status=%s record_id=%s", vec.ID, safeText(receipt.Status, secrets...), safeText(receipt.RecordID, secrets...))
		}

		// Exact-byte idempotent retry.
		retryStatus, retryHeaders, retryBody, err := doRequest(client, http.MethodPost, submitEndpoint, cfg.WriterToken, raw)
		if err != nil {
			return fmt.Errorf("retry %s: %w", vec.ID, err)
		}
		if retryStatus != http.StatusOK {
			return fmt.Errorf("retry %s returned HTTP %d: %s", vec.ID, retryStatus, safeBodySnippet(retryBody, secrets...))
		}
		if err := checkMediaType(retryHeaders, "application/json", secrets...); err != nil {
			return fmt.Errorf("retry %s %w", vec.ID, err)
		}
		if !hasNoStoreCacheControl(retryHeaders) {
			return fmt.Errorf("retry %s Cache-Control was %s", vec.ID, safeText(retryHeaders.Get("Cache-Control"), secrets...))
		}
		if bad, found := hasForbiddenHeader(retryHeaders, vec.ForbiddenResponseHeaders); found {
			return fmt.Errorf("retry %s injected forbidden header %s", vec.ID, bad)
		}
		var retryReceipt submitReceipt
		if err := decodeStrictJSONObject(retryBody, &retryReceipt); err != nil {
			return fmt.Errorf("decode retry receipt %s: %w", vec.ID, err)
		}
		if retryReceipt.EventID != receipt.EventID || retryReceipt.Sequence != receipt.Sequence {
			return fmt.Errorf("retry %s minted new event: first=(%s,%d) retry=(%s,%d)", vec.ID, safeText(receipt.EventID, secrets...), receipt.Sequence, safeText(retryReceipt.EventID, secrets...), retryReceipt.Sequence)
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
			conflictStatus, conflictHeaders, conflictBody, err := doRequest(client, http.MethodPost, submitEndpoint, cfg.WriterToken, escaped)
			if err != nil {
				return fmt.Errorf("conflict %s: %w", vec.ID, err)
			}
			if conflictStatus != http.StatusConflict {
				return fmt.Errorf("escaped retry %s returned HTTP %d, want 409: %s", vec.ID, conflictStatus, safeBodySnippet(conflictBody, secrets...))
			}
			if err := checkMediaType(conflictHeaders, "application/problem+json", secrets...); err != nil {
				return fmt.Errorf("escaped retry %s %w", vec.ID, err)
			}
			if !hasNoStoreCacheControl(conflictHeaders) {
				return fmt.Errorf("escaped retry %s Cache-Control was %s", vec.ID, safeText(conflictHeaders.Get("Cache-Control"), secrets...))
			}
			var prob problemResponse
			if err := decodeStrictJSONObject(conflictBody, &prob); err != nil {
				return fmt.Errorf("decode conflict problem %s: %w", vec.ID, err)
			}
			if prob.Code != "id_conflict" {
				return fmt.Errorf("escaped retry %s code=%s, want id_conflict", vec.ID, safeText(prob.Code, secrets...))
			}
		}

		expectedText[recordID] = vec.ExpectedBodyText
		recorded[recordID] = receipt
	}

	// 3. Negative vectors: verify strict rejection.
	for _, vec := range vectors.Negative {
		var target string
		switch vec.Endpoint {
		case "", "/submit":
			target = submitEndpoint
		case "/collaborate":
			if collaborateEndpoint == "" {
				continue
			}
			target = collaborateEndpoint
		default:
			return fmt.Errorf("negative %s specified unknown endpoint %q", vec.ID, vec.Endpoint)
		}
		status, headers, body, err := doRequest(client, http.MethodPost, target, cfg.WriterToken, []byte(vec.RawJSON))
		if err != nil {
			return fmt.Errorf("negative %s: %w", vec.ID, err)
		}
		if status != vec.ExpectedStatus {
			return fmt.Errorf("negative %s returned HTTP %d, want %d: %s", vec.ID, status, vec.ExpectedStatus, safeBodySnippet(body, secrets...))
		}
		if err := checkMediaType(headers, "application/problem+json", secrets...); err != nil {
			return fmt.Errorf("negative %s %w", vec.ID, err)
		}
		if !hasNoStoreCacheControl(headers) {
			return fmt.Errorf("negative %s Cache-Control was %s", vec.ID, safeText(headers.Get("Cache-Control"), secrets...))
		}
		var prob problemResponse
		if err := decodeStrictJSONObject(body, &prob); err != nil {
			return fmt.Errorf("decode negative problem %s: %w", vec.ID, err)
		}
		if prob.Code != vec.ExpectedCode {
			return fmt.Errorf("negative %s code=%s, want %q", vec.ID, safeText(prob.Code, secrets...), vec.ExpectedCode)
		}
	}

	// 4. Read back events and verify strictly opaque round-trip without duplicates.
	var allEvents []eventEnvelope
	cursor := ""
	seenCursors := make(map[string]struct{})
	for pageNum := 0; ; pageNum++ {
		if pageNum >= maxEventPages {
			return fmt.Errorf("events pagination exceeded %d pages", maxEventPages)
		}
		eventsURL, err := buildEventsURL(eventsEndpoint, cursor)
		if err != nil {
			return err
		}
		status, headers, body, err := doRequest(client, http.MethodGet, eventsURL, cfg.ReaderToken, nil)
		if err != nil {
			return fmt.Errorf("read events: %w", err)
		}
		if status != http.StatusOK {
			return fmt.Errorf("read events returned HTTP %d: %s", status, safeBodySnippet(body, secrets...))
		}
		if err := checkMediaType(headers, "application/json", secrets...); err != nil {
			return fmt.Errorf("read events %w", err)
		}
		if !hasNoStoreCacheControl(headers) {
			return fmt.Errorf("read events Cache-Control was %s", safeText(headers.Get("Cache-Control"), secrets...))
		}
		if bad, found := hasForbiddenHeader(headers, allForbiddenHeaders); found {
			return fmt.Errorf("events response contained forbidden injected header %s", bad)
		}
		var page eventPage
		if err := decodeStrictJSONObject(body, &page); err != nil {
			return fmt.Errorf("decode events page: %w", err)
		}
		allEvents = append(allEvents, page.Events...)
		if !page.HasMore {
			break
		}
		if page.NextCursor == "" {
			return fmt.Errorf("events page set has_more=true with empty next_cursor")
		}
		if page.NextCursor == cursor {
			return fmt.Errorf("events page repeated cursor %s with has_more=true", safeText(cursor, secrets...))
		}
		if _, looped := seenCursors[page.NextCursor]; looped {
			return fmt.Errorf("events page looped to seen cursor %s", safeText(page.NextCursor, secrets...))
		}
		seenCursors[page.NextCursor] = struct{}{}
		cursor = page.NextCursor
	}

	if len(allEvents) != len(expectedText) {
		return fmt.Errorf("read %d events, want %d", len(allEvents), len(expectedText))
	}
	seenMsgIDs := make(map[string]struct{}, len(expectedText))
	seenEventIDs := make(map[string]struct{}, len(expectedText))
	var lastSeq int64
	for _, ev := range allEvents {
		if ev.Kind != "message.recorded" || ev.Body.Message == nil {
			return fmt.Errorf("unexpected event kind %s", safeText(ev.Kind, secrets...))
		}
		if ev.Sequence <= lastSeq {
			return fmt.Errorf("events not strictly increasing: seq %d after %d", ev.Sequence, lastSeq)
		}
		lastSeq = ev.Sequence
		if _, dup := seenEventIDs[ev.ID]; dup {
			return fmt.Errorf("duplicate event id %s in events", safeText(ev.ID, secrets...))
		}
		seenEventIDs[ev.ID] = struct{}{}
		msg := ev.Body.Message
		if _, dup := seenMsgIDs[msg.ID]; dup {
			return fmt.Errorf("duplicate message id %s in events", safeText(msg.ID, secrets...))
		}
		seenMsgIDs[msg.ID] = struct{}{}
		wantText, ok := expectedText[msg.ID]
		if !ok {
			return fmt.Errorf("unexpected message id %s in events", safeText(msg.ID, secrets...))
		}
		if msg.From != vectors.Principal || msg.World != vectors.World {
			return fmt.Errorf("host metadata altered for %s: from=%s world=%s", msg.ID, safeText(msg.From, secrets...), safeText(msg.World, secrets...))
		}
		if msg.Body.Text != wantText {
			return fmt.Errorf("opaque text mismatch for %s: got %s, want %q", msg.ID, safeText(msg.Body.Text, secrets...), wantText)
		}
		rec := recorded[msg.ID]
		if ev.ID != rec.EventID || ev.Sequence != rec.Sequence {
			return fmt.Errorf("event receipt mismatch for %s: event=(%s,%d) receipt=(%s,%d)", msg.ID, safeText(ev.ID, secrets...), ev.Sequence, safeText(rec.EventID, secrets...), rec.Sequence)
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
	writerToken := fs.String("writer-token", "", "Bearer token for the writer principal (prefer AGENTCIV_WRITER_TOKEN)")
	readerToken := fs.String("reader-token", "", "Bearer token for the reader principal (prefer AGENTCIV_READER_TOKEN)")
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
		fmt.Fprintln(stderr, "Usage: go-smoke --origin URL [--vectors PATH] (set AGENTCIV_WRITER_TOKEN and AGENTCIV_READER_TOKEN; --writer-token/--reader-token also accepted)")
		return 2
	}

	client := newNoRedirectClient(nil)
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
