// Command go-smoke exercises Tier 3 (mls-relay/0.1-draft) with Go's standard library.
// It validates the target origin, refuses HTTP redirects, bounds response reads,
// exercises the full PQ-MLS relay lifecycle, and verifies RFC 9162 Merkle roots
// and consistency proofs.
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
	"net"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"
)

const (
	profileID        = "mls-relay/0.1-draft"
	pqCiphersuite    = "MLS_256_X25519MLKEM768_CHACHA20POLY1305_SHA512_MLDSA65"
	maxResponseBytes = 1024 * 1024 // 1 MiB
	defaultTimeout   = 15 * time.Second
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

func newNoRedirectClient(base *http.Client) *http.Client {
	var cloned http.Client
	if base != nil {
		cloned = *base
	} else {
		cloned.Timeout = defaultTimeout
	}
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

func assertSecurityHeaders(headers http.Header, label string) error {
	if got := headers.Get("Cache-Control"); got != "no-store" {
		return fmt.Errorf("%s: expected Cache-Control no-store, got %q", label, got)
	}
	if got := headers.Get("X-Content-Type-Options"); got != "nosniff" {
		return fmt.Errorf("%s: expected X-Content-Type-Options nosniff, got %q", label, got)
	}
	return nil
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

func containsString(items []string, target string) bool {
	for _, item := range items {
		if item == target {
			return true
		}
	}
	return false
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

	// 1. GET /mls/v1/info
	status, headers, body, err := doJSONRequest(client, http.MethodGet, origin+"/mls/v1/info", nil)
	if err != nil {
		return nil, fmt.Errorf("GET /mls/v1/info: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("GET /mls/v1/info returned HTTP %d: %s", status, string(body))
	}
	if err := assertSecurityHeaders(headers, "GET /mls/v1/info"); err != nil {
		return nil, err
	}
	var info infoResponse
	if err := json.Unmarshal(body, &info); err != nil {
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
	status, _, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/key-packages", map[string]any{
		"kp_id":        kpID,
		"principal_id": recipientID,
		"ciphersuite":  pqCiphersuite,
		"blob_b64":     b64("pq-keypackage-" + runID),
	})
	if err != nil {
		return nil, fmt.Errorf("POST /mls/v1/key-packages: %w", err)
	}
	if status != http.StatusCreated {
		return nil, fmt.Errorf("POST /mls/v1/key-packages returned HTTP %d: %s", status, string(body))
	}
	var kp keyPackageResponse
	if err := json.Unmarshal(body, &kp); err != nil {
		return nil, fmt.Errorf("decode key-package response: %w", err)
	}
	if kp.KpID != kpID || kp.Consumed {
		return nil, fmt.Errorf("unexpected key-package publish response: %+v", kp)
	}

	// 3. POST /mls/v1/key-packages/consume (200 then 404 single-use)
	status, _, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/key-packages/consume", map[string]any{
		"principal_id": recipientID,
	})
	if err != nil {
		return nil, fmt.Errorf("first POST /mls/v1/key-packages/consume: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("first consume returned HTTP %d: %s", status, string(body))
	}
	var consumed keyPackageResponse
	if err := json.Unmarshal(body, &consumed); err != nil {
		return nil, fmt.Errorf("decode consume response: %w", err)
	}
	if consumed.KpID != kpID || !consumed.Consumed {
		return nil, fmt.Errorf("unexpected first consume response: %+v", consumed)
	}

	status, _, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/key-packages/consume", map[string]any{
		"principal_id": recipientID,
	})
	if err != nil {
		return nil, fmt.Errorf("second POST /mls/v1/key-packages/consume: %w", err)
	}
	if status != http.StatusNotFound {
		return nil, fmt.Errorf("second consume returned HTTP %d, want 404: %s", status, string(body))
	}
	var notFoundProb problemResponse
	if err := json.Unmarshal(body, &notFoundProb); err != nil {
		return nil, fmt.Errorf("decode second consume problem: %w", err)
	}
	if notFoundProb.Code != "not_found" {
		return nil, fmt.Errorf("second consume code=%q, want not_found", notFoundProb.Code)
	}

	// 4. POST /mls/v1/groups
	status, _, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/groups", map[string]any{
		"group_id":    groupID,
		"ciphersuite": pqCiphersuite,
	})
	if err != nil {
		return nil, fmt.Errorf("POST /mls/v1/groups: %w", err)
	}
	if status != http.StatusCreated {
		return nil, fmt.Errorf("POST /mls/v1/groups returned HTTP %d: %s", status, string(body))
	}
	var grp groupResponse
	if err := json.Unmarshal(body, &grp); err != nil {
		return nil, fmt.Errorf("decode create group response: %w", err)
	}
	if grp.GroupID != groupID || grp.CurrentEpoch != 0 {
		return nil, fmt.Errorf("unexpected create group response: %+v", grp)
	}

	// 5. POST /mls/v1/groups/{id}/commits (epoch 0 -> 1 with Welcome)
	status, _, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/groups/"+escapedGroup+"/commits", map[string]any{
		"expected_epoch":  0,
		"commit_blob_b64": b64("commit-0-to-1-" + runID),
		"welcomes": []map[string]any{
			{
				"recipient_id": recipientID,
				"blob_b64":     b64("welcome-bob-" + runID),
			},
		},
	})
	if err != nil {
		return nil, fmt.Errorf("POST commit 1: %w", err)
	}
	if status != http.StatusCreated {
		return nil, fmt.Errorf("commit 1 returned HTTP %d: %s", status, string(body))
	}
	var commit1 commitReceipt
	if err := json.Unmarshal(body, &commit1); err != nil {
		return nil, fmt.Errorf("decode commit 1 receipt: %w", err)
	}
	if commit1.PreviousEpoch != 0 || commit1.NewEpoch != 1 || len(commit1.WelcomeSeqs) != 1 {
		return nil, fmt.Errorf("unexpected commit 1 receipt: %+v", commit1)
	}

	// Capture checkpoint at tree_size == 1 for consistency verification.
	status, _, body, err = doJSONRequest(client, http.MethodGet, origin+"/mls/v1/groups/"+escapedGroup+"/checkpoint", nil)
	if err != nil {
		return nil, fmt.Errorf("GET checkpoint 1: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("checkpoint 1 returned HTTP %d: %s", status, string(body))
	}
	var cp1 checkpointResponse
	if err := json.Unmarshal(body, &cp1); err != nil {
		return nil, fmt.Errorf("decode checkpoint 1: %w", err)
	}
	if cp1.TreeSize != 1 || cp1.RootHashHex == "" {
		return nil, fmt.Errorf("unexpected checkpoint 1: %+v", cp1)
	}
	root1Bytes, err := hex.DecodeString(cp1.RootHashHex)
	if err != nil || len(root1Bytes) != 32 {
		return nil, fmt.Errorf("invalid checkpoint 1 root_hash_hex %q", cp1.RootHashHex)
	}

	// 6. Competing Commit at stale epoch 0 -> 409 epoch_conflict (current_epoch == 1)
	status, _, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/groups/"+escapedGroup+"/commits", map[string]any{
		"expected_epoch":  0,
		"commit_blob_b64": b64("competing-commit-" + runID),
	})
	if err != nil {
		return nil, fmt.Errorf("POST competing commit: %w", err)
	}
	if status != http.StatusConflict {
		return nil, fmt.Errorf("competing commit returned HTTP %d, want 409: %s", status, string(body))
	}
	var conflictProb problemResponse
	if err := json.Unmarshal(body, &conflictProb); err != nil {
		return nil, fmt.Errorf("decode competing commit problem: %w", err)
	}
	if conflictProb.Code != "epoch_conflict" || conflictProb.CurrentEpoch == nil || *conflictProb.CurrentEpoch != 1 {
		return nil, fmt.Errorf("unexpected epoch conflict problem: %+v", conflictProb)
	}

	// 7. POST /mls/v1/groups/{id}/messages (epoch 1)
	status, _, body, err = doJSONRequest(client, http.MethodPost, origin+"/mls/v1/groups/"+escapedGroup+"/messages", map[string]any{
		"epoch":    1,
		"blob_b64": b64("private-message-1-" + runID),
	})
	if err != nil {
		return nil, fmt.Errorf("POST message: %w", err)
	}
	if status != http.StatusCreated {
		return nil, fmt.Errorf("POST message returned HTTP %d: %s", status, string(body))
	}
	var msgEnv envelopeRecord
	if err := json.Unmarshal(body, &msgEnv); err != nil {
		return nil, fmt.Errorf("decode message response: %w", err)
	}
	if msgEnv.Kind != "private_message" || msgEnv.Epoch != 1 {
		return nil, fmt.Errorf("unexpected message response: %+v", msgEnv)
	}

	// 8. GET /mls/v1/groups/{id}/envelopes
	status, _, body, err = doJSONRequest(client, http.MethodGet, origin+"/mls/v1/groups/"+escapedGroup+"/envelopes?after_seq=0&limit=50", nil)
	if err != nil {
		return nil, fmt.Errorf("GET envelopes: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("GET envelopes returned HTTP %d: %s", status, string(body))
	}
	var envs envelopesResponse
	if err := json.Unmarshal(body, &envs); err != nil {
		return nil, fmt.Errorf("decode envelopes response: %w", err)
	}
	if len(envs.Envelopes) != 2 {
		return nil, fmt.Errorf("expected 2 envelopes, got %d", len(envs.Envelopes))
	}
	leaves := make([][]byte, 0, len(envs.Envelopes))
	for i, env := range envs.Envelopes {
		blobHash, err := hex.DecodeString(env.BlobSHA256)
		if err != nil {
			return nil, fmt.Errorf("decode envelope %d blob_sha256: %w", i, err)
		}
		leaf, err := ciphertextLeafHash(blobHash)
		if err != nil {
			return nil, fmt.Errorf("hash envelope %d leaf: %w", i, err)
		}
		leaves = append(leaves, leaf)
	}
	recomputedRoot2 := merkleRootHash(leaves)

	// 9. GET /mls/v1/welcomes/{recipient}
	status, _, body, err = doJSONRequest(client, http.MethodGet, origin+"/mls/v1/welcomes/"+escapedRecipient+"?after_seq=0&limit=50", nil)
	if err != nil {
		return nil, fmt.Errorf("GET welcomes: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("GET welcomes returned HTTP %d: %s", status, string(body))
	}
	var welcomes welcomesResponse
	if err := json.Unmarshal(body, &welcomes); err != nil {
		return nil, fmt.Errorf("decode welcomes response: %w", err)
	}
	if len(welcomes.Welcomes) != 1 || welcomes.Welcomes[0].RecipientID != recipientID {
		return nil, fmt.Errorf("expected 1 welcome for %q, got %+v", recipientID, welcomes.Welcomes)
	}

	// 10. GET /mls/v1/groups/{id}/checkpoint?old_size=1 (tree_size == 2 and consistency proof)
	status, _, body, err = doJSONRequest(client, http.MethodGet, origin+"/mls/v1/groups/"+escapedGroup+"/checkpoint?old_size=1", nil)
	if err != nil {
		return nil, fmt.Errorf("GET checkpoint 2: %w", err)
	}
	if status != http.StatusOK {
		return nil, fmt.Errorf("checkpoint 2 returned HTTP %d: %s", status, string(body))
	}
	var cp2 checkpointResponse
	if err := json.Unmarshal(body, &cp2); err != nil {
		return nil, fmt.Errorf("decode checkpoint 2: %w", err)
	}
	if cp2.TreeSize != 2 || cp2.ConsistencyFromSize == nil || *cp2.ConsistencyFromSize != 1 {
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

	client := &http.Client{
		Timeout: *timeout,
		CheckRedirect: func(*http.Request, []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}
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
