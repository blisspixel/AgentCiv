// Command go-smoke exercises Tier 3 (mls-relay/0.1-draft) with Go's standard library.
// It validates the target origin, refuses HTTP redirects and ambient proxies,
// bounds response reads, exercises the full PQ-MLS relay lifecycle, verifies
// every returned blob digest and security header, and verifies RFC 9162 Merkle
// roots and consistency proofs.
package main

import (
	"bytes"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"math/bits"
	"mime"
	"net"
	"net/http"
	"net/url"
	"os"
	"slices"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"
)

const (
	profileID        = "mls-relay/0.1-draft"
	pqCiphersuite    = "MLS_256_X25519MLKEM768_CHACHA20POLY1305_SHA512_MLDSA65"
	maxResponseBytes = 1024 * 1024 // 1 MiB
	defaultTimeout   = 15 * time.Second
	maxSnippetBytes  = 256
	userAgent        = "AgentCivMlsRelayGoSmoke/0.1 (+https://github.com/blisspixel/AgentCiv)"
)

var (
	rfc9162LeafPrefix = []byte{0x00}
	rfc9162NodePrefix = []byte{0x01}
	emptyRootHash     = sha256.Sum256(nil)
)

type smokeConfig struct {
	Origin string
	Prefix string
}

type smokeSummary struct {
	Outcome             string `json:"outcome"`
	Profile             string `json:"profile"`
	Origin              string `json:"origin"`
	GroupID             string `json:"group_id"`
	RecipientID         string `json:"recipient_id"`
	TreeSize            uint64 `json:"tree_size"`
	RootHashHex         string `json:"root_hash_hex"`
	ConsistencyVerified bool   `json:"consistency_verified"`
}

type infoResponse struct {
	Profile               string   `json:"profile"`
	WritesEnabled         bool     `json:"writes_enabled"`
	RetentionSeconds      int64    `json:"retention_seconds"`
	SupportedCiphersuites []string `json:"supported_ciphersuites"`
	OutsideSystems        string   `json:"outside_systems"`
}

type keyPackageResponse struct {
	KpID        string `json:"kp_id"`
	PrincipalID string `json:"principal_id"`
	Ciphersuite string `json:"ciphersuite"`
	BlobB64     string `json:"blob_b64"`
	BlobSHA256  string `json:"blob_sha256"`
	Consumed    bool   `json:"consumed"`
}

type groupResponse struct {
	GroupID      string `json:"group_id"`
	Ciphersuite  string `json:"ciphersuite"`
	CurrentEpoch uint64 `json:"current_epoch"`
}

type commitReceipt struct {
	GroupID       string   `json:"group_id"`
	PreviousEpoch uint64   `json:"previous_epoch"`
	NewEpoch      uint64   `json:"new_epoch"`
	CommitSeq     uint64   `json:"commit_seq"`
	WelcomeSeqs   []uint64 `json:"welcome_seqs"`
}

type envelopeRecord struct {
	Seq         uint64 `json:"seq"`
	GroupID     string `json:"group_id"`
	Kind        string `json:"kind"`
	Epoch       uint64 `json:"epoch"`
	RecipientID string `json:"recipient_id"`
	BlobB64     string `json:"blob_b64"`
	BlobSHA256  string `json:"blob_sha256"`
}

type envelopesResponse struct {
	GroupID      string           `json:"group_id"`
	AfterSeq     uint64           `json:"after_seq"`
	Limit        int              `json:"limit"`
	Envelopes    []envelopeRecord `json:"envelopes"`
	NextAfterSeq uint64           `json:"next_after_seq"`
}

type welcomesResponse struct {
	RecipientID  string           `json:"recipient_id"`
	AfterSeq     uint64           `json:"after_seq"`
	Limit        int              `json:"limit"`
	Welcomes     []envelopeRecord `json:"welcomes"`
	NextAfterSeq uint64           `json:"next_after_seq"`
}

type checkpointResponse struct {
	GroupID             string   `json:"group_id"`
	TreeSize            uint64   `json:"tree_size"`
	RootHashHex         string   `json:"root_hash_hex"`
	ConsistencyFromSize *uint64  `json:"consistency_from_size"`
	ConsistencyProofHex []string `json:"consistency_proof_hex"`
}

type problemResponse struct {
	Status       int     `json:"status"`
	Code         string  `json:"code"`
	Title        string  `json:"title"`
	Detail       string  `json:"detail"`
	CurrentEpoch *uint64 `json:"current_epoch"`
}

func encodeNoEscapeHTML(v any) ([]byte, error) {
	var buf bytes.Buffer
	enc := json.NewEncoder(&buf)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(v); err != nil {
		return nil, err
	}
	return bytes.TrimSuffix(buf.Bytes(), []byte("\n")), nil
}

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

func safeBodySnippet(body []byte) string {
	text := string(body)
	if len(text) > maxSnippetBytes {
		cut := maxSnippetBytes
		for cut > 0 && !utf8.RuneStart(text[cut]) {
			cut--
		}
		text = text[:cut] + "...(truncated)"
	}
	return fmt.Sprintf("%q", text)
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

func doRequest(client *http.Client, method, targetURL string, body []byte) (int, http.Header, []byte, error) {
	var reader io.Reader
	if body != nil {
		reader = bytes.NewReader(body)
	}
	req, err := http.NewRequest(method, targetURL, reader)
	if err != nil {
		return 0, nil, nil, err
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("User-Agent", userAgent)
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

func doJSONRequest(client *http.Client, method, targetURL string, payload any) (int, http.Header, []byte, error) {
	var raw []byte
	if payload != nil {
		var err error
		raw, err = encodeNoEscapeHTML(payload)
		if err != nil {
			return 0, nil, nil, fmt.Errorf("encode request body: %w", err)
		}
	}
	return doRequest(client, method, targetURL, raw)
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

func assertSecurityHeaders(headers http.Header, label string) error {
	hasNoStore := false
	for _, val := range headers.Values("Cache-Control") {
		if headerHasNoStore(val) {
			hasNoStore = true
			break
		}
	}
	if !hasNoStore {
		return fmt.Errorf("%s: expected Cache-Control no-store, got %q", label, headers.Get("Cache-Control"))
	}
	ctoValues := headers.Values("X-Content-Type-Options")
	if len(ctoValues) != 1 || !strings.EqualFold(strings.TrimSpace(ctoValues[0]), "nosniff") {
		return fmt.Errorf("%s: expected single X-Content-Type-Options nosniff, got %q", label, headers.Get("X-Content-Type-Options"))
	}
	return nil
}

func assertContentType(headers http.Header, want, label string) error {
	ctValues := headers.Values("Content-Type")
	if len(ctValues) != 1 {
		return fmt.Errorf("%s: expected single Content-Type %s, got %d headers", label, want, len(ctValues))
	}
	raw := ctValues[0]
	mediaType, _, err := mime.ParseMediaType(raw)
	if err != nil || !strings.EqualFold(mediaType, want) {
		return fmt.Errorf("%s: expected Content-Type %s, got %q", label, want, raw)
	}
	return nil
}

func assertResponseHeaders(headers http.Header, wantMediaType, label string) error {
	if err := assertSecurityHeaders(headers, label); err != nil {
		return err
	}
	return assertContentType(headers, wantMediaType, label)
}

func ciphertextLeafHash(blobSHA256 []byte) ([]byte, error) {
	if len(blobSHA256) != 32 {
		return nil, fmt.Errorf("blob_sha256 must be 32 bytes, got %d", len(blobSHA256))
	}
	h := sha256.New()
	h.Write(rfc9162LeafPrefix)
	h.Write(blobSHA256)
	return h.Sum(nil), nil
}

func nodeHash(left, right []byte) []byte {
	h := sha256.New()
	h.Write(rfc9162NodePrefix)
	h.Write(left)
	h.Write(right)
	return h.Sum(nil)
}

func largestPowerOfTwoLessThan(n int) int {
	return 1 << (bits.Len(uint(n-1)) - 1)
}

func merkleRootHash(leaves [][]byte) []byte {
	n := len(leaves)
	if n == 0 {
		out := make([]byte, len(emptyRootHash))
		copy(out, emptyRootHash[:])
		return out
	}
	if n == 1 {
		out := make([]byte, len(leaves[0]))
		copy(out, leaves[0])
		return out
	}
	k := largestPowerOfTwoLessThan(n)
	return nodeHash(merkleRootHash(leaves[:k]), merkleRootHash(leaves[k:]))
}

func verifyConsistencyProof(firstSize, secondSize uint64, firstRoot, secondRoot []byte, proof [][]byte) bool {
	if len(firstRoot) != 32 || len(secondRoot) != 32 {
		return false
	}
	for _, node := range proof {
		if len(node) != 32 {
			return false
		}
	}
	if firstSize > secondSize {
		return false
	}
	if firstSize == 0 && !bytes.Equal(firstRoot, emptyRootHash[:]) {
		return false
	}
	if firstSize == secondSize {
		return len(proof) == 0 && bytes.Equal(firstRoot, secondRoot)
	}
	if firstSize == 0 {
		return len(proof) == 0
	}
	if len(proof) == 0 {
		return false
	}

	fn := firstSize - 1
	sn := secondSize - 1
	for (fn & 1) == 1 {
		fn >>= 1
		sn >>= 1
	}

	var fr, sr []byte
	var rest [][]byte
	if (firstSize & (firstSize - 1)) == 0 {
		fr = firstRoot
		sr = firstRoot
		rest = proof
	} else {
		fr = proof[0]
		sr = proof[0]
		rest = proof[1:]
	}

	for _, node := range rest {
		if sn == 0 {
			return false
		}
		if (fn&1) == 1 || fn == sn {
			fr = nodeHash(node, fr)
			sr = nodeHash(node, sr)
			for fn != 0 && (fn&1) == 0 {
				fn >>= 1
				sn >>= 1
			}
		} else {
			sr = nodeHash(sr, node)
		}
		fn >>= 1
		sn >>= 1
	}

	return sn == 0 && bytes.Equal(fr, firstRoot) && bytes.Equal(sr, secondRoot)
}

func randomPrefix() (string, error) {
	var raw [5]byte
	if _, err := rand.Read(raw[:]); err != nil {
		return "", err
	}
	return hex.EncodeToString(raw[:]), nil
}

func b64(s string) string {
	return base64.StdEncoding.EncodeToString([]byte(s))
}

func sha256Hex(raw []byte) string {
	sum := sha256.Sum256(raw)
	return hex.EncodeToString(sum[:])
}

func verifyEnvelopeBlob(env envelopeRecord, expectedB64, expectedSHA256Hex, label string) ([]byte, error) {
	if env.BlobB64 != expectedB64 {
		return nil, fmt.Errorf("%s: returned blob_b64 does not match submitted payload", label)
	}
	decoded, err := base64.StdEncoding.DecodeString(env.BlobB64)
	if err != nil {
		return nil, fmt.Errorf("%s: decode blob_b64: %w", label, err)
	}
	computedHex := sha256Hex(decoded)
	if computedHex != expectedSHA256Hex || env.BlobSHA256 != expectedSHA256Hex {
		return nil, fmt.Errorf("%s: blob_sha256 mismatch (got %q, computed %q, expected %q)", label, env.BlobSHA256, computedHex, expectedSHA256Hex)
	}
	digestBytes, err := hex.DecodeString(computedHex)
	if err != nil {
		return nil, err
	}
	return ciphertextLeafHash(digestBytes)
}

func containsString(items []string, target string) bool {
	return slices.Contains(items, target)
}

func runSmoke(cfg smokeConfig, client *http.Client) (*smokeSummary, error) {
	origin, _, err := validateOrigin(cfg.Origin)
	if err != nil {
		return nil, err
	}
	client = newNoRedirectClient(client)

	runID := cfg.Prefix
	if runID == "" {
		runID, err = randomPrefix()
		if err != nil {
			return nil, fmt.Errorf("generate run prefix: %w", err)
		}
	}
	kpID := "kp:" + runID + ":bob-01"
	recipientID := "bob-" + runID + "#02"
	groupID := "grp:" + runID + ":pq-room"
	escapedGroup := url.PathEscape(groupID)
	escapedRecipient := url.PathEscape(recipientID)

	kpPayload := []byte("pq-keypackage-" + runID)
	kpBlobB64 := base64.StdEncoding.EncodeToString(kpPayload)
	kpSHA256 := sha256Hex(kpPayload)
	commitPayload := []byte("commit-0-to-1-" + runID)
	commitBlobB64 := base64.StdEncoding.EncodeToString(commitPayload)
	commitSHA256 := sha256Hex(commitPayload)
	welcomePayload := []byte("welcome-bob-" + runID)
	welcomeBlobB64 := base64.StdEncoding.EncodeToString(welcomePayload)
	welcomeSHA256 := sha256Hex(welcomePayload)
	msgPayload := []byte("private-message-1-" + runID)
	msgBlobB64 := base64.StdEncoding.EncodeToString(msgPayload)
	msgSHA256 := sha256Hex(msgPayload)

	// 1. GET /mls/v1/info
	status, headers, body, err := doJSONRequest(client, http.MethodGet, origin+"/mls/v1/info", nil)
	if err != nil {
		return nil, fmt.Errorf("GET /mls/v1/info: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("GET /mls/v1/info returned HTTP %d: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/json", "GET /mls/v1/info"); err != nil {
		return nil, err
	}
	var info infoResponse
	if err := decodeStrictJSONObject(body, &info); err != nil {
		return nil, fmt.Errorf("decode /mls/v1/info: %w", err)
	}
	if info.Profile != profileID {
		return nil, fmt.Errorf("unexpected profile %q, want %q", info.Profile, profileID)
	}
	if !info.WritesEnabled {
		return nil, fmt.Errorf("relay writes_enabled must be true for smoke lifecycle")
	}
	if info.OutsideSystems != "not_granted" {
		return nil, fmt.Errorf("unexpected outside_systems %q, want %q", info.OutsideSystems, "not_granted")
	}
	if !containsString(info.SupportedCiphersuites, pqCiphersuite) {
		return nil, fmt.Errorf("relay did not advertise %s", pqCiphersuite)
	}

	// 2. POST /mls/v1/key-packages
	status, headers, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/key-packages", map[string]any{
		"kp_id":        kpID,
		"principal_id": recipientID,
		"ciphersuite":  pqCiphersuite,
		"blob_b64":     kpBlobB64,
	})
	if err != nil {
		return nil, fmt.Errorf("POST /mls/v1/key-packages: %w", err)
	}
	if status != http.StatusCreated {
		return nil, fmt.Errorf("POST /mls/v1/key-packages returned HTTP %d: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/json", "POST /mls/v1/key-packages"); err != nil {
		return nil, err
	}
	var kp keyPackageResponse
	if err := decodeStrictJSONObject(body, &kp); err != nil {
		return nil, fmt.Errorf("decode key-package response: %w", err)
	}
	if kp.KpID != kpID || kp.PrincipalID != recipientID || kp.Ciphersuite != pqCiphersuite || kp.Consumed {
		return nil, fmt.Errorf("unexpected key-package publish response: %+v", kp)
	}

	// 3. POST /mls/v1/key-packages/consume (200 then 404 single-use)
	status, headers, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/key-packages/consume", map[string]any{
		"principal_id": recipientID,
	})
	if err != nil {
		return nil, fmt.Errorf("first POST /mls/v1/key-packages/consume: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("first consume returned HTTP %d: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/json", "POST /mls/v1/key-packages/consume"); err != nil {
		return nil, err
	}
	var consumed keyPackageResponse
	if err := decodeStrictJSONObject(body, &consumed); err != nil {
		return nil, fmt.Errorf("decode consume response: %w", err)
	}
	if consumed.KpID != kpID || consumed.PrincipalID != recipientID || consumed.Ciphersuite != pqCiphersuite || !consumed.Consumed {
		return nil, fmt.Errorf("unexpected first consume response: %+v", consumed)
	}
	if consumed.BlobB64 != kpBlobB64 {
		return nil, fmt.Errorf("consumed key-package blob_b64 mismatch")
	}
	if consumed.BlobSHA256 != kpSHA256 {
		return nil, fmt.Errorf("consumed key-package blob_sha256 mismatch")
	}

	status, headers, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/key-packages/consume", map[string]any{
		"principal_id": recipientID,
	})
	if err != nil {
		return nil, fmt.Errorf("second POST /mls/v1/key-packages/consume: %w", err)
	}
	if status != http.StatusNotFound {
		return nil, fmt.Errorf("second consume returned HTTP %d, want 404: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/problem+json", "second consume"); err != nil {
		return nil, err
	}
	var notFoundProb problemResponse
	if err := decodeStrictJSONObject(body, &notFoundProb); err != nil {
		return nil, fmt.Errorf("decode second consume problem: %w", err)
	}
	if notFoundProb.Code != "not_found" {
		return nil, fmt.Errorf("second consume code=%q, want not_found", notFoundProb.Code)
	}

	// 4. POST /mls/v1/groups
	status, headers, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/groups", map[string]any{
		"group_id":    groupID,
		"ciphersuite": pqCiphersuite,
	})
	if err != nil {
		return nil, fmt.Errorf("POST /mls/v1/groups: %w", err)
	}
	if status != http.StatusCreated {
		return nil, fmt.Errorf("POST /mls/v1/groups returned HTTP %d: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/json", "POST /mls/v1/groups"); err != nil {
		return nil, err
	}
	var grp groupResponse
	if err := decodeStrictJSONObject(body, &grp); err != nil {
		return nil, fmt.Errorf("decode create group response: %w", err)
	}
	if grp.GroupID != groupID || grp.Ciphersuite != pqCiphersuite || grp.CurrentEpoch != 0 {
		return nil, fmt.Errorf("unexpected create group response: %+v", grp)
	}

	// 5. POST /mls/v1/groups/{id}/commits (epoch 0 -> 1 with Welcome)
	status, headers, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/groups/"+escapedGroup+"/commits", map[string]any{
		"expected_epoch":  0,
		"commit_blob_b64": commitBlobB64,
		"welcomes": []map[string]any{
			{
				"recipient_id": recipientID,
				"blob_b64":     welcomeBlobB64,
			},
		},
	})
	if err != nil {
		return nil, fmt.Errorf("POST commit 1: %w", err)
	}
	if status != http.StatusCreated {
		return nil, fmt.Errorf("commit 1 returned HTTP %d: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/json", "POST commit 1"); err != nil {
		return nil, err
	}
	var commit1 commitReceipt
	if err := decodeStrictJSONObject(body, &commit1); err != nil {
		return nil, fmt.Errorf("decode commit 1 receipt: %w", err)
	}
	if commit1.GroupID != groupID || commit1.PreviousEpoch != 0 || commit1.NewEpoch != 1 || len(commit1.WelcomeSeqs) != 1 {
		return nil, fmt.Errorf("unexpected commit 1 receipt: %+v", commit1)
	}

	// Capture checkpoint at tree_size == 1 for consistency verification.
	status, headers, body, err = doJSONRequest(client, http.MethodGet, origin+"/mls/v1/groups/"+escapedGroup+"/checkpoint", nil)
	if err != nil {
		return nil, fmt.Errorf("GET checkpoint 1: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("checkpoint 1 returned HTTP %d: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/json", "GET checkpoint 1"); err != nil {
		return nil, err
	}
	var cp1 checkpointResponse
	if err := decodeStrictJSONObject(body, &cp1); err != nil {
		return nil, fmt.Errorf("decode checkpoint 1: %w", err)
	}
	if cp1.GroupID != groupID || cp1.TreeSize != 1 || cp1.RootHashHex == "" {
		return nil, fmt.Errorf("unexpected checkpoint 1: %+v", cp1)
	}
	root1Bytes, err := hex.DecodeString(cp1.RootHashHex)
	if err != nil || len(root1Bytes) != 32 {
		return nil, fmt.Errorf("invalid checkpoint 1 root_hash_hex %q", cp1.RootHashHex)
	}

	// 6. Competing Commit at stale epoch 0 -> 409 epoch_conflict (current_epoch == 1)
	status, headers, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/groups/"+escapedGroup+"/commits", map[string]any{
		"expected_epoch":  0,
		"commit_blob_b64": b64("competing-commit-" + runID),
	})
	if err != nil {
		return nil, fmt.Errorf("POST competing commit: %w", err)
	}
	if status != http.StatusConflict {
		return nil, fmt.Errorf("competing commit returned HTTP %d, want 409: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/problem+json", "POST competing commit"); err != nil {
		return nil, err
	}
	var conflictProb problemResponse
	if err := decodeStrictJSONObject(body, &conflictProb); err != nil {
		return nil, fmt.Errorf("decode competing commit problem: %w", err)
	}
	if conflictProb.Code != "epoch_conflict" || conflictProb.CurrentEpoch == nil || *conflictProb.CurrentEpoch != 1 {
		return nil, fmt.Errorf("unexpected epoch conflict problem: %+v", conflictProb)
	}

	// 7. POST /mls/v1/groups/{id}/messages (epoch 1)
	status, headers, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/groups/"+escapedGroup+"/messages", map[string]any{
		"epoch":    1,
		"blob_b64": msgBlobB64,
	})
	if err != nil {
		return nil, fmt.Errorf("POST message: %w", err)
	}
	if status != http.StatusCreated {
		return nil, fmt.Errorf("POST message returned HTTP %d: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/json", "POST message"); err != nil {
		return nil, err
	}
	var msgEnv envelopeRecord
	if err := decodeStrictJSONObject(body, &msgEnv); err != nil {
		return nil, fmt.Errorf("decode message response: %w", err)
	}
	if msgEnv.GroupID != groupID || msgEnv.Kind != "private_message" || msgEnv.Epoch != 1 {
		return nil, fmt.Errorf("unexpected message response: %+v", msgEnv)
	}
	if _, err := verifyEnvelopeBlob(msgEnv, msgBlobB64, msgSHA256, "POST message"); err != nil {
		return nil, err
	}

	// 8. GET /mls/v1/groups/{id}/envelopes: verify returned blobs, hashes, metadata, and Merkle roots.
	status, headers, body, err = doJSONRequest(client, http.MethodGet, origin+"/mls/v1/groups/"+escapedGroup+"/envelopes?after_seq=0&limit=50", nil)
	if err != nil {
		return nil, fmt.Errorf("GET envelopes: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("GET envelopes returned HTTP %d: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/json", "GET envelopes"); err != nil {
		return nil, err
	}
	var envs envelopesResponse
	if err := decodeStrictJSONObject(body, &envs); err != nil {
		return nil, fmt.Errorf("decode envelopes response: %w", err)
	}
	if envs.GroupID != groupID || len(envs.Envelopes) != 2 {
		return nil, fmt.Errorf("expected 2 envelopes for %q, got %d", groupID, len(envs.Envelopes))
	}
	e0, e1 := envs.Envelopes[0], envs.Envelopes[1]
	if e0.Seq != commit1.CommitSeq || e0.GroupID != groupID || e0.Kind != "commit" || e0.Epoch != 1 {
		return nil, fmt.Errorf("envelope 0 metadata mismatch: %+v", e0)
	}
	if e1.Seq != msgEnv.Seq || e1.Seq <= e0.Seq || e1.GroupID != groupID || e1.Kind != "private_message" || e1.Epoch != 1 {
		return nil, fmt.Errorf("envelope 1 metadata mismatch: %+v", e1)
	}
	leaf0, err := verifyEnvelopeBlob(e0, commitBlobB64, commitSHA256, "envelope 0 (commit)")
	if err != nil {
		return nil, err
	}
	leaf1, err := verifyEnvelopeBlob(e1, msgBlobB64, msgSHA256, "envelope 1 (private_message)")
	if err != nil {
		return nil, err
	}
	if !bytes.Equal(root1Bytes, leaf0) {
		return nil, fmt.Errorf("checkpoint 1 root_hash_hex %s does not match commit leaf hash %s", cp1.RootHashHex, hex.EncodeToString(leaf0))
	}
	recomputedRoot2 := merkleRootHash([][]byte{leaf0, leaf1})

	// 9. GET /mls/v1/welcomes/{recipient}
	status, headers, body, err = doJSONRequest(client, http.MethodGet, origin+"/mls/v1/welcomes/"+escapedRecipient+"?after_seq=0&limit=50", nil)
	if err != nil {
		return nil, fmt.Errorf("GET welcomes: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("GET welcomes returned HTTP %d: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/json", "GET welcomes"); err != nil {
		return nil, err
	}
	var welcomes welcomesResponse
	if err := decodeStrictJSONObject(body, &welcomes); err != nil {
		return nil, fmt.Errorf("decode welcomes response: %w", err)
	}
	if welcomes.RecipientID != recipientID || len(welcomes.Welcomes) != 1 {
		return nil, fmt.Errorf("expected 1 welcome for %q, got %+v", recipientID, welcomes.Welcomes)
	}
	wel := welcomes.Welcomes[0]
	if wel.Seq != commit1.WelcomeSeqs[0] || wel.GroupID != groupID || wel.Kind != "welcome" || wel.Epoch != 1 || wel.RecipientID != recipientID {
		return nil, fmt.Errorf("welcome metadata mismatch: %+v", wel)
	}
	if _, err := verifyEnvelopeBlob(wel, welcomeBlobB64, welcomeSHA256, "welcome 0"); err != nil {
		return nil, err
	}

	// 10. GET /mls/v1/groups/{id}/checkpoint?old_size=1 (tree_size == 2 and consistency proof)
	status, headers, body, err = doJSONRequest(client, http.MethodGet, origin+"/mls/v1/groups/"+escapedGroup+"/checkpoint?old_size=1", nil)
	if err != nil {
		return nil, fmt.Errorf("GET checkpoint 2: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("checkpoint 2 returned HTTP %d: %s", status, safeBodySnippet(body))
	}
	if err := assertResponseHeaders(headers, "application/json", "GET checkpoint 2"); err != nil {
		return nil, err
	}
	var cp2 checkpointResponse
	if err := decodeStrictJSONObject(body, &cp2); err != nil {
		return nil, fmt.Errorf("decode checkpoint 2: %w", err)
	}
	if cp2.GroupID != groupID || cp2.TreeSize != 2 || cp2.ConsistencyFromSize == nil || *cp2.ConsistencyFromSize != 1 {
		return nil, fmt.Errorf("unexpected checkpoint 2 metadata: %+v", cp2)
	}
	root2Bytes, err := hex.DecodeString(cp2.RootHashHex)
	if err != nil || len(root2Bytes) != 32 {
		return nil, fmt.Errorf("invalid checkpoint 2 root_hash_hex %q", cp2.RootHashHex)
	}
	if !bytes.Equal(root2Bytes, recomputedRoot2) {
		return nil, fmt.Errorf("relay root_hash_hex %s does not match client-recomputed RFC 9162 root %s", cp2.RootHashHex, hex.EncodeToString(recomputedRoot2))
	}
	proofBytes := make([][]byte, 0, len(cp2.ConsistencyProofHex))
	for i, h := range cp2.ConsistencyProofHex {
		decoded, err := hex.DecodeString(h)
		if err != nil || len(decoded) != 32 {
			return nil, fmt.Errorf("invalid consistency proof hash %d: %q", i, h)
		}
		proofBytes = append(proofBytes, decoded)
	}
	if !verifyConsistencyProof(1, 2, root1Bytes, root2Bytes, proofBytes) {
		return nil, fmt.Errorf("RFC 9162 consistency proof failed verification for 1 -> 2")
	}

	return &smokeSummary{
		Outcome:             "ok",
		Profile:             profileID,
		Origin:              origin,
		GroupID:             groupID,
		RecipientID:         recipientID,
		TreeSize:            cp2.TreeSize,
		RootHashHex:         cp2.RootHashHex,
		ConsistencyVerified: true,
	}, nil
}

func runCLI(args []string, stdout, stderr io.Writer) int {
	fs := flag.NewFlagSet("go-smoke", flag.ContinueOnError)
	fs.SetOutput(stderr)
	origin := fs.String("origin", "", "Loopback HTTP or HTTPS relay origin (for example http://127.0.0.1:8788)")
	prefix := fs.String("prefix", "", "Optional identifier prefix for deterministic runs")
	timeout := fs.Duration("timeout", defaultTimeout, "Per-request HTTP timeout")
	if err := fs.Parse(args); err != nil {
		return 2
	}

	if *origin == "" {
		fmt.Fprintln(stderr, "Usage: go-smoke --origin URL [--prefix PREFIX] [--timeout DURATION]")
		return 2
	}
	if *timeout <= 0 {
		fmt.Fprintln(stderr, "timeout must be positive")
		return 2
	}

	client := newNoRedirectClient(&http.Client{Timeout: *timeout})
	summary, err := runSmoke(smokeConfig{
		Origin: *origin,
		Prefix: *prefix,
	}, client)
	if err != nil {
		fmt.Fprintf(stderr, "mls-relay go-smoke failed: %v\n", err)
		return 1
	}
	out, err := json.MarshalIndent(summary, "", "  ")
	if err != nil {
		fmt.Fprintf(stderr, "encode summary: %v\n", err)
		return 1
	}
	fmt.Fprintln(stdout, string(out))
	return 0
}

func main() {
	os.Exit(runCLI(os.Args[1:], os.Stdout, os.Stderr))
}
