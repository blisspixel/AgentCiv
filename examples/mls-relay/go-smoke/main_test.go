package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/base64"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"maps"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"unicode/utf8"
)

type mockKeyPackage struct {
	KpID        string
	PrincipalID string
	Ciphersuite string
	BlobB64     string
	Consumed    bool
}

type mockGroup struct {
	GroupID      string
	Ciphersuite  string
	CurrentEpoch uint64
	Envelopes    []envelopeRecord
	Leaves       [][]byte
}

func buildConsistencySubproof(m, n int, leaves [][]byte, startFromOldRoot bool) [][]byte {
	if m == n {
		if startFromOldRoot {
			return nil
		}
		return [][]byte{merkleRootHash(leaves[:m])}
	}
	k := largestPowerOfTwoLessThan(n)
	if m <= k {
		sub := buildConsistencySubproof(m, k, leaves[:k], startFromOldRoot)
		return append(sub, merkleRootHash(leaves[k:n]))
	}
	sub := buildConsistencySubproof(m-k, n-k, leaves[k:n], false)
	return append(sub, merkleRootHash(leaves[:k]))
}

func buildConsistencyProof(firstSize, secondSize int, leaves [][]byte) [][]byte {
	if firstSize == 0 || firstSize == secondSize {
		return nil
	}
	return buildConsistencySubproof(firstSize, secondSize, leaves[:secondSize], true)
}

type mockRelayOptions struct {
	writesEnabled           bool
	outsideSystems          string
	profileOverride         string
	omitPQCiphersuite       bool
	omitSecurityHeader      bool
	omitSecondStepSecHeader bool
	tamperRoot              bool
	tamperProof             bool
	tamperEnvelopeBlob      bool
	tamperEnvelopeSHA       bool
	tamperWelcomeBlob       bool
	tamperConsumedBlob      bool
}

func newMockRelay(t *testing.T, opts mockRelayOptions) *httptest.Server {
	t.Helper()
	profile := opts.profileOverride
	if profile == "" {
		profile = profileID
	}
	outside := opts.outsideSystems
	if outside == "" {
		outside = "not_granted"
	}

	var (
		mu          sync.Mutex
		keyPackages []*mockKeyPackage
		groups      = make(map[string]*mockGroup)
		welcomes    = make(map[string][]envelopeRecord)
		nextSeq     uint64
	)

	writeJSON := func(w http.ResponseWriter, status int, payload any) {
		w.Header().Set("Content-Type", "application/json")
		if !opts.omitSecurityHeader {
			w.Header().Set("Cache-Control", "no-store")
			w.Header().Set("X-Content-Type-Options", "nosniff")
		}
		w.WriteHeader(status)
		_ = json.NewEncoder(w).Encode(payload)
	}

	writeProblem := func(w http.ResponseWriter, status int, code string, extra map[string]any) {
		w.Header().Set("Content-Type", "application/problem+json")
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("X-Content-Type-Options", "nosniff")
		w.WriteHeader(status)
		doc := map[string]any{
			"type":   "https://agentciv.io/problems/" + code,
			"title":  code,
			"status": status,
			"code":   code,
		}
		maps.Copy(doc, extra)
		_ = json.NewEncoder(w).Encode(doc)
	}

	hashBlob := func(b64Data string) (string, []byte, error) {
		raw, err := base64.StdEncoding.DecodeString(b64Data)
		if err != nil {
			return "", nil, err
		}
		sum := sha256.Sum256(raw)
		leaf, err := ciphertextLeafHash(sum[:])
		if err != nil {
			return "", nil, err
		}
		return hex.EncodeToString(sum[:]), leaf, nil
	}

	return httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		escapedPath := r.URL.EscapedPath()

		switch {
		case r.Method == http.MethodGet && escapedPath == "/mls/v1/info":
			suites := []string{pqCiphersuite}
			if opts.omitPQCiphersuite {
				suites = []string{"MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519"}
			}
			writeJSON(w, http.StatusOK, map[string]any{
				"profile":                 profile,
				"writes_enabled":          opts.writesEnabled,
				"retention_seconds":       86400,
				"supported_ciphersuites":  suites,
				"max_opaque_blob_bytes":   65536,
				"max_envelopes_per_group": 10000,
				"content_trust":           "untrusted_opaque_ciphertext",
				"outside_systems":         outside,
			})

		case r.Method == http.MethodPost && escapedPath == "/mls/v1/key-packages":
			var req struct {
				KpID        string `json:"kp_id"`
				PrincipalID string `json:"principal_id"`
				Ciphersuite string `json:"ciphersuite"`
				BlobB64     string `json:"blob_b64"`
			}
			if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
				writeProblem(w, http.StatusBadRequest, "malformed_json", nil)
				return
			}
			mu.Lock()
			kp := &mockKeyPackage{
				KpID:        req.KpID,
				PrincipalID: req.PrincipalID,
				Ciphersuite: req.Ciphersuite,
				BlobB64:     req.BlobB64,
				Consumed:    false,
			}
			keyPackages = append(keyPackages, kp)
			mu.Unlock()
			if opts.omitSecondStepSecHeader {
				w.Header().Set("Content-Type", "application/json")
				w.WriteHeader(http.StatusCreated)
				_ = json.NewEncoder(w).Encode(map[string]any{
					"kp_id":        kp.KpID,
					"principal_id": kp.PrincipalID,
					"ciphersuite":  kp.Ciphersuite,
					"consumed":     kp.Consumed,
				})
				return
			}
			writeJSON(w, http.StatusCreated, map[string]any{
				"kp_id":        kp.KpID,
				"principal_id": kp.PrincipalID,
				"ciphersuite":  kp.Ciphersuite,
				"consumed":     kp.Consumed,
			})

		case r.Method == http.MethodPost && escapedPath == "/mls/v1/key-packages/consume":
			var req struct {
				PrincipalID string `json:"principal_id"`
			}
			if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
				writeProblem(w, http.StatusBadRequest, "malformed_json", nil)
				return
			}
			mu.Lock()
			var found *mockKeyPackage
			for _, kp := range keyPackages {
				if kp.PrincipalID == req.PrincipalID && !kp.Consumed {
					kp.Consumed = true
					found = kp
					break
				}
			}
			mu.Unlock()
			if found == nil {
				writeProblem(w, http.StatusNotFound, "not_found", nil)
				return
			}
			consumedBlob := found.BlobB64
			if opts.tamperConsumedBlob {
				consumedBlob = b64("tampered-kp")
			}
			kpDecoded, _ := base64.StdEncoding.DecodeString(consumedBlob)
			writeJSON(w, http.StatusOK, map[string]any{
				"kp_id":        found.KpID,
				"principal_id": found.PrincipalID,
				"ciphersuite":  found.Ciphersuite,
				"blob_b64":     consumedBlob,
				"blob_sha256":  sha256Hex(kpDecoded),
				"consumed":     found.Consumed,
			})

		case r.Method == http.MethodPost && escapedPath == "/mls/v1/groups":
			var req struct {
				GroupID     string `json:"group_id"`
				Ciphersuite string `json:"ciphersuite"`
			}
			if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
				writeProblem(w, http.StatusBadRequest, "malformed_json", nil)
				return
			}
			mu.Lock()
			grp := &mockGroup{
				GroupID:      req.GroupID,
				Ciphersuite:  req.Ciphersuite,
				CurrentEpoch: 0,
			}
			groups[req.GroupID] = grp
			mu.Unlock()
			writeJSON(w, http.StatusCreated, map[string]any{
				"group_id":      grp.GroupID,
				"ciphersuite":   grp.Ciphersuite,
				"current_epoch": grp.CurrentEpoch,
			})

		case r.Method == http.MethodPost && strings.HasPrefix(escapedPath, "/mls/v1/groups/") && strings.HasSuffix(escapedPath, "/commits"):
			rawID := strings.TrimSuffix(strings.TrimPrefix(escapedPath, "/mls/v1/groups/"), "/commits")
			groupID, err := url.PathUnescape(rawID)
			if err != nil {
				writeProblem(w, http.StatusBadRequest, "invalid_input", nil)
				return
			}
			var req struct {
				ExpectedEpoch uint64 `json:"expected_epoch"`
				CommitBlobB64 string `json:"commit_blob_b64"`
				Welcomes      []struct {
					RecipientID string `json:"recipient_id"`
					BlobB64     string `json:"blob_b64"`
				} `json:"welcomes"`
			}
			if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
				writeProblem(w, http.StatusBadRequest, "malformed_json", nil)
				return
			}
			blobHex, leaf, err := hashBlob(req.CommitBlobB64)
			if err != nil {
				writeProblem(w, http.StatusBadRequest, "invalid_input", nil)
				return
			}
			mu.Lock()
			grp, ok := groups[groupID]
			if !ok {
				mu.Unlock()
				writeProblem(w, http.StatusNotFound, "not_found", nil)
				return
			}
			if grp.CurrentEpoch != req.ExpectedEpoch {
				cur := grp.CurrentEpoch
				mu.Unlock()
				writeProblem(w, http.StatusConflict, "epoch_conflict", map[string]any{
					"current_epoch": cur,
				})
				return
			}
			prevEpoch := grp.CurrentEpoch
			grp.CurrentEpoch++
			nextSeq++
			commitSeq := nextSeq
			grp.Envelopes = append(grp.Envelopes, envelopeRecord{
				Seq:        commitSeq,
				GroupID:    groupID,
				Kind:       "commit",
				Epoch:      grp.CurrentEpoch,
				BlobB64:    req.CommitBlobB64,
				BlobSHA256: blobHex,
			})
			grp.Leaves = append(grp.Leaves, leaf)

			welcomeSeqs := make([]uint64, 0, len(req.Welcomes))
			for _, wel := range req.Welcomes {
				wHex, _, err := hashBlob(wel.BlobB64)
				if err != nil {
					mu.Unlock()
					writeProblem(w, http.StatusBadRequest, "invalid_input", nil)
					return
				}
				nextSeq++
				welcomeSeqs = append(welcomeSeqs, nextSeq)
				welcomes[wel.RecipientID] = append(welcomes[wel.RecipientID], envelopeRecord{
					Seq:         nextSeq,
					GroupID:     groupID,
					Kind:        "welcome",
					Epoch:       grp.CurrentEpoch,
					RecipientID: wel.RecipientID,
					BlobB64:     wel.BlobB64,
					BlobSHA256:  wHex,
				})
			}
			newEpoch := grp.CurrentEpoch
			mu.Unlock()
			writeJSON(w, http.StatusCreated, map[string]any{
				"group_id":       groupID,
				"previous_epoch": prevEpoch,
				"new_epoch":      newEpoch,
				"commit_seq":     commitSeq,
				"welcome_seqs":   welcomeSeqs,
			})

		case r.Method == http.MethodPost && strings.HasPrefix(escapedPath, "/mls/v1/groups/") && strings.HasSuffix(escapedPath, "/messages"):
			rawID := strings.TrimSuffix(strings.TrimPrefix(escapedPath, "/mls/v1/groups/"), "/messages")
			groupID, err := url.PathUnescape(rawID)
			if err != nil {
				writeProblem(w, http.StatusBadRequest, "invalid_input", nil)
				return
			}
			var req struct {
				Epoch   uint64 `json:"epoch"`
				BlobB64 string `json:"blob_b64"`
			}
			if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
				writeProblem(w, http.StatusBadRequest, "malformed_json", nil)
				return
			}
			blobHex, leaf, err := hashBlob(req.BlobB64)
			if err != nil {
				writeProblem(w, http.StatusBadRequest, "invalid_input", nil)
				return
			}
			mu.Lock()
			grp, ok := groups[groupID]
			if !ok {
				mu.Unlock()
				writeProblem(w, http.StatusNotFound, "not_found", nil)
				return
			}
			nextSeq++
			env := envelopeRecord{
				Seq:        nextSeq,
				GroupID:    groupID,
				Kind:       "private_message",
				Epoch:      req.Epoch,
				BlobB64:    req.BlobB64,
				BlobSHA256: blobHex,
			}
			grp.Envelopes = append(grp.Envelopes, env)
			grp.Leaves = append(grp.Leaves, leaf)
			mu.Unlock()
			writeJSON(w, http.StatusCreated, env)

		case r.Method == http.MethodGet && strings.HasPrefix(escapedPath, "/mls/v1/groups/") && strings.HasSuffix(escapedPath, "/envelopes"):
			rawID := strings.TrimSuffix(strings.TrimPrefix(escapedPath, "/mls/v1/groups/"), "/envelopes")
			groupID, err := url.PathUnescape(rawID)
			if err != nil {
				writeProblem(w, http.StatusBadRequest, "invalid_input", nil)
				return
			}
			mu.Lock()
			grp, ok := groups[groupID]
			if !ok {
				mu.Unlock()
				writeProblem(w, http.StatusNotFound, "not_found", nil)
				return
			}
			items := append([]envelopeRecord(nil), grp.Envelopes...)
			mu.Unlock()
			if len(items) > 0 {
				if opts.tamperEnvelopeBlob {
					items[0].BlobB64 = b64("tampered-commit")
				}
				if opts.tamperEnvelopeSHA {
					items[0].BlobSHA256 = strings.Repeat("0", 64)
				}
			}
			var next uint64
			if len(items) > 0 {
				next = items[len(items)-1].Seq
			}
			writeJSON(w, http.StatusOK, envelopesResponse{
				GroupID:      groupID,
				AfterSeq:     0,
				Limit:        50,
				Envelopes:    items,
				NextAfterSeq: next,
			})

		case r.Method == http.MethodGet && strings.HasPrefix(escapedPath, "/mls/v1/welcomes/"):
			rawRecip := strings.TrimPrefix(escapedPath, "/mls/v1/welcomes/")
			recipientID, err := url.PathUnescape(rawRecip)
			if err != nil {
				writeProblem(w, http.StatusBadRequest, "invalid_input", nil)
				return
			}
			mu.Lock()
			items := append([]envelopeRecord(nil), welcomes[recipientID]...)
			mu.Unlock()
			if len(items) > 0 && opts.tamperWelcomeBlob {
				items[0].BlobB64 = b64("tampered-welcome")
			}
			var next uint64
			if len(items) > 0 {
				next = items[len(items)-1].Seq
			}
			writeJSON(w, http.StatusOK, welcomesResponse{
				RecipientID:  recipientID,
				AfterSeq:     0,
				Limit:        50,
				Welcomes:     items,
				NextAfterSeq: next,
			})

		case r.Method == http.MethodGet && strings.HasPrefix(escapedPath, "/mls/v1/groups/") && strings.HasSuffix(escapedPath, "/checkpoint"):
			rawID := strings.TrimSuffix(strings.TrimPrefix(escapedPath, "/mls/v1/groups/"), "/checkpoint")
			groupID, err := url.PathUnescape(rawID)
			if err != nil {
				writeProblem(w, http.StatusBadRequest, "invalid_input", nil)
				return
			}
			mu.Lock()
			grp, ok := groups[groupID]
			if !ok {
				mu.Unlock()
				writeProblem(w, http.StatusNotFound, "not_found", nil)
				return
			}
			leaves := append([][]byte(nil), grp.Leaves...)
			mu.Unlock()

			root := merkleRootHash(leaves)
			if opts.tamperRoot && len(leaves) >= 2 {
				root[0] ^= 0xff
			}
			resp := map[string]any{
				"group_id":      groupID,
				"tree_size":     len(leaves),
				"root_hash_hex": hex.EncodeToString(root),
			}
			if oldStr := r.URL.Query().Get("old_size"); oldStr != "" {
				oldSize, err := strconv.Atoi(oldStr)
				if err != nil || oldSize < 0 || oldSize > len(leaves) {
					writeProblem(w, http.StatusBadRequest, "invalid_input", nil)
					return
				}
				proof := buildConsistencyProof(oldSize, len(leaves), leaves)
				if opts.tamperProof && len(proof) > 0 {
					bad := append([]byte(nil), proof[0]...)
					bad[0] ^= 0xff
					proof[0] = bad
				}
				proofHex := make([]string, 0, len(proof))
				for _, node := range proof {
					proofHex = append(proofHex, hex.EncodeToString(node))
				}
				resp["consistency_from_size"] = oldSize
				resp["consistency_proof_hex"] = proofHex
			}
			writeJSON(w, http.StatusOK, resp)

		default:
			writeProblem(w, http.StatusNotFound, "not_found", nil)
		}
	}))
}

func TestValidateOrigin(t *testing.T) {
	allowed := []string{
		"http://127.0.0.1:8788",
		"http://127.0.0.1",
		"http://[::1]:8788",
		"http://localhost:8788",
		"http://LOCALHOST:8788/",
		"https://relay.example.org",
		"https://relay.example.org:8443/",
	}
	for _, raw := range allowed {
		if _, _, err := validateOrigin(raw); err != nil {
			t.Errorf("validateOrigin(%q) unexpected error: %v", raw, err)
		}
	}

	rejected := []string{
		"",
		"http://example.com",
		"http://10.0.0.1:8788",
		"https://user:pass@relay.example.org",
		"http://user@127.0.0.1:8788",
		"http://127.0.0.1:8788#frag",
		"http://127.0.0.1:8788#",
		"http://127.0.0.1:8788?x=1",
		"https://relay.example.org/mls/v1/info",
		"ftp://127.0.0.1:8788",
		"http:opaque",
		"http://",
	}
	for _, raw := range rejected {
		if _, _, err := validateOrigin(raw); err == nil {
			t.Errorf("validateOrigin(%q) succeeded, want error", raw)
		}
	}
}

func TestRedirectRefusal(t *testing.T) {
	var targetHits atomic.Int32
	target := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		targetHits.Add(1)
		w.WriteHeader(http.StatusOK)
	}))
	defer target.Close()

	redirector := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, target.URL+"/mls/v1/info", http.StatusFound)
	}))
	defer redirector.Close()

	_, err := runSmoke(smokeConfig{Origin: redirector.URL, Prefix: "redir"}, redirector.Client())
	if err == nil {
		t.Fatalf("runSmoke succeeded on 302 redirect, want error")
	}
	if !strings.Contains(err.Error(), "HTTP 302") {
		t.Fatalf("expected HTTP 302 error, got: %v", err)
	}
	if targetHits.Load() != 0 {
		t.Fatalf("redirect target received %d requests, want 0", targetHits.Load())
	}
}

func TestDoRequestRejectsOversizedResponse(t *testing.T) {
	oversized := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(http.StatusOK)
		_, _ = w.Write(bytes.Repeat([]byte("a"), maxResponseBytes+1))
	}))
	defer oversized.Close()

	_, _, _, err := doRequest(newNoRedirectClient(oversized.Client()), http.MethodGet, oversized.URL, nil)
	if err == nil {
		t.Fatalf("doRequest succeeded on oversized response, want error")
	}
	if !strings.Contains(err.Error(), "exceeded") {
		t.Fatalf("expected size limit error, got: %v", err)
	}

	exact := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(http.StatusOK)
		_, _ = w.Write(bytes.Repeat([]byte("b"), maxResponseBytes))
	}))
	defer exact.Close()

	status, _, data, err := doRequest(newNoRedirectClient(exact.Client()), http.MethodGet, exact.URL, nil)
	if err != nil {
		t.Fatalf("doRequest failed on exact maxResponseBytes response: %v", err)
	}
	if status != http.StatusOK || len(data) != maxResponseBytes {
		t.Fatalf("got status=%d len=%d, want 200 and %d", status, len(data), maxResponseBytes)
	}
}

func TestRFC9162ConsistencyProofVerification(t *testing.T) {
	leaves := make([][]byte, 5)
	for i := range leaves {
		sum := sha256.Sum256([]byte{byte(i + 1)})
		leaf, err := ciphertextLeafHash(sum[:])
		if err != nil {
			t.Fatalf("ciphertextLeafHash: %v", err)
		}
		leaves[i] = leaf
	}

	for first := 1; first <= len(leaves); first++ {
		for second := first; second <= len(leaves); second++ {
			root1 := merkleRootHash(leaves[:first])
			root2 := merkleRootHash(leaves[:second])
			proof := buildConsistencyProof(first, second, leaves)
			if !verifyConsistencyProof(uint64(first), uint64(second), root1, root2, proof) {
				t.Fatalf("valid proof failed for %d -> %d", first, second)
			}
			if first < second && len(proof) > 0 {
				tampered := append([]byte(nil), proof[0]...)
				tampered[0] ^= 0x01
				badProof := append([][]byte{tampered}, proof[1:]...)
				if verifyConsistencyProof(uint64(first), uint64(second), root1, root2, badProof) {
					t.Fatalf("tampered proof unexpectedly verified for %d -> %d", first, second)
				}
			}
		}
	}
}

func TestRunSmokeFullLifecycleAgainstMockRelay(t *testing.T) {
	srv := newMockRelay(t, mockRelayOptions{
		writesEnabled:  true,
		outsideSystems: "not_granted",
	})
	defer srv.Close()

	summary, err := runSmoke(smokeConfig{
		Origin: srv.URL,
		Prefix: "test01",
	}, srv.Client())
	if err != nil {
		t.Fatalf("runSmoke failed: %v", err)
	}
	if summary.Outcome != "ok" {
		t.Fatalf("outcome=%q, want ok", summary.Outcome)
	}
	if summary.Profile != profileID {
		t.Fatalf("profile=%q, want %q", summary.Profile, profileID)
	}
	if summary.TreeSize != 2 {
		t.Fatalf("tree_size=%d, want 2", summary.TreeSize)
	}
	if !summary.ConsistencyVerified {
		t.Fatalf("expected consistency_verified=true")
	}
}

func TestRFC9162EdgeCases(t *testing.T) {
	if _, err := ciphertextLeafHash([]byte("short")); err == nil {
		t.Fatalf("ciphertextLeafHash accepted non-32-byte input")
	}
	if !bytes.Equal(merkleRootHash(nil), emptyRootHash[:]) {
		t.Fatalf("empty Merkle tree root mismatch")
	}
	if verifyConsistencyProof(2, 1, emptyRootHash[:], emptyRootHash[:], nil) {
		t.Fatalf("expected false when firstSize > secondSize")
	}
	wrongEmpty := make([]byte, 32)
	wrongEmpty[0] = 1
	if verifyConsistencyProof(0, 1, wrongEmpty, wrongEmpty, nil) {
		t.Fatalf("expected false when firstSize == 0 and firstRoot != emptyRootHash")
	}
	if !verifyConsistencyProof(0, 2, emptyRootHash[:], wrongEmpty, nil) {
		t.Fatalf("expected true for valid empty-to-nonempty consistency proof")
	}
	if verifyConsistencyProof(1, 2, wrongEmpty, wrongEmpty, nil) {
		t.Fatalf("expected false for missing proof nodes")
	}
}

func TestRunSmokeFullLifecycleWithGeneratedPrefix(t *testing.T) {
	srv := newMockRelay(t, mockRelayOptions{
		writesEnabled:  true,
		outsideSystems: "not_granted",
	})
	defer srv.Close()

	summary, err := runSmoke(smokeConfig{
		Origin: srv.URL,
	}, nil)
	if err != nil {
		t.Fatalf("runSmoke with generated prefix failed: %v", err)
	}
	if summary.TreeSize != 2 || !summary.ConsistencyVerified {
		t.Fatalf("unexpected summary: %+v", summary)
	}
}

func TestRunSmokeRejectsInvalidRelayState(t *testing.T) {
	t.Run("invalid_origin", func(t *testing.T) {
		_, err := runSmoke(smokeConfig{Origin: "http://example.com"}, nil)
		if err == nil || !strings.Contains(err.Error(), "non-loopback") {
			t.Fatalf("expected non-loopback error, got: %v", err)
		}
	})

	t.Run("writes_disabled", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: false})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "ro"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "writes_enabled") {
			t.Fatalf("expected writes_enabled error, got: %v", err)
		}
	})

	t.Run("wrong_profile", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, profileOverride: "other/0.1"})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "prof"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "unexpected profile") {
			t.Fatalf("expected profile error, got: %v", err)
		}
	})

	t.Run("missing_security_headers", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, omitSecurityHeader: true})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "hdr"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "Cache-Control") {
			t.Fatalf("expected Cache-Control error, got: %v", err)
		}
	})

	t.Run("missing_pq_ciphersuite", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, omitPQCiphersuite: true})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "pq"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), pqCiphersuite) {
			t.Fatalf("expected PQ ciphersuite error, got: %v", err)
		}
	})

	t.Run("outside_systems_mismatch", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, outsideSystems: "granted"})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "os"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "outside_systems") {
			t.Fatalf("expected outside_systems error, got: %v", err)
		}
	})

	t.Run("tampered_checkpoint_root", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, tamperRoot: true})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "badroot"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "does not match client-recomputed") {
			t.Fatalf("expected root mismatch error, got: %v", err)
		}
	})

	t.Run("tampered_consistency_proof", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, tamperProof: true})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "badproof"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "consistency proof failed") {
			t.Fatalf("expected consistency proof error, got: %v", err)
		}
	})
}

func TestRunCLI(t *testing.T) {
	var stdout, stderr bytes.Buffer
	if code := runCLI([]string{"--unknown-flag"}, &stdout, &stderr); code != 2 {
		t.Fatalf("unknown flag exit code=%d, want 2", code)
	}
	stdout.Reset()
	stderr.Reset()
	if code := runCLI(nil, &stdout, &stderr); code != 2 {
		t.Fatalf("missing origin exit code=%d, want 2", code)
	}

	if err := assertSecurityHeaders(http.Header{"Cache-Control": []string{"no-store"}}, "test"); err == nil || !strings.Contains(err.Error(), "X-Content-Type-Options") {
		t.Fatalf("expected X-Content-Type-Options error, got: %v", err)
	}

	stdout.Reset()
	stderr.Reset()
	if code := runCLI([]string{"--origin", "http://example.com"}, &stdout, &stderr); code != 1 {
		t.Fatalf("non-loopback origin exit code=%d, want 1", code)
	}

	srv := newMockRelay(t, mockRelayOptions{writesEnabled: true})
	defer srv.Close()
	stdout.Reset()
	stderr.Reset()
	if code := runCLI([]string{"--origin", srv.URL, "--prefix", "cli01"}, &stdout, &stderr); code != 0 {
		t.Fatalf("valid CLI run exit code=%d, want 0, stderr=%s", code, stderr.String())
	}
	if !strings.Contains(stdout.String(), `"consistency_verified": true`) {
		t.Fatalf("expected consistency_verified in stdout, got: %s", stdout.String())
	}
}

func merkleEventLeafHash(eventID string, sequence uint64, timestamp string, originalRecordSHA256 []byte) []byte {
	h := sha256.New()
	h.Write(rfc9162LeafPrefix)
	h.Write([]byte("agentciv-merkle-leaf/0.1\x00"))
	var lenBuf [8]byte
	binary.BigEndian.PutUint64(lenBuf[:], uint64(len(eventID)))
	h.Write(lenBuf[:])
	h.Write([]byte(eventID))
	binary.BigEndian.PutUint64(lenBuf[:], sequence)
	h.Write(lenBuf[:])
	binary.BigEndian.PutUint64(lenBuf[:], uint64(len(timestamp)))
	h.Write(lenBuf[:])
	h.Write([]byte(timestamp))
	h.Write(originalRecordSHA256)
	return h.Sum(nil)
}

func formatC2SPCheckpoint(origin string, treeSize uint64, root []byte) string {
	return fmt.Sprintf("%s\n%d\n%s\n", origin, treeSize, base64.StdEncoding.EncodeToString(root))
}

func TestCrossLanguageMerkleRFC9162Vector(t *testing.T) {
	vectorPath := filepath.Join("..", "..", "..", "conformance", "vectors", "pq-preimage-vectors.json")
	raw, err := os.ReadFile(vectorPath)
	if err != nil {
		t.Fatalf("read %s: %v", vectorPath, err)
	}

	var doc struct {
		Format        string `json:"format"`
		MerkleRFC9162 struct {
			Origin   string `json:"origin"`
			TreeSize uint64 `json:"tree_size"`
			Leaves   []struct {
				EventID              string `json:"event_id"`
				Sequence             uint64 `json:"sequence"`
				Timestamp            string `json:"timestamp"`
				OriginalRecordSHA256 string `json:"original_record_sha256"`
				ExpectedLeafHashHex  string `json:"expected_leaf_hash_hex"`
			} `json:"leaves"`
			ExpectedLeafHash0      string `json:"expected_leaf_hash_0"`
			ExpectedRootHashHex    string `json:"expected_root_hash_hex"`
			ExpectedRootHashB64    string `json:"expected_root_hash_b64"`
			ExpectedC2SPCheckpoint string `json:"expected_c2sp_checkpoint"`
		} `json:"merkle_rfc9162"`
	}
	if err := json.Unmarshal(raw, &doc); err != nil {
		t.Fatalf("unmarshal %s: %v", vectorPath, err)
	}
	if doc.Format != "agentciv-pq-preimage-vectors/0.1" {
		t.Fatalf("unexpected format %q", doc.Format)
	}

	mv := doc.MerkleRFC9162
	if uint64(len(mv.Leaves)) != mv.TreeSize {
		t.Fatalf("leaves count=%d, want tree_size=%d", len(mv.Leaves), mv.TreeSize)
	}

	leaves := make([][]byte, 0, len(mv.Leaves))
	for i, entry := range mv.Leaves {
		origSHA, err := hex.DecodeString(entry.OriginalRecordSHA256)
		if err != nil || len(origSHA) != 32 {
			t.Fatalf("leaf %d invalid original_record_sha256 %q: %v", i, entry.OriginalRecordSHA256, err)
		}
		leaf := merkleEventLeafHash(entry.EventID, entry.Sequence, entry.Timestamp, origSHA)
		gotHex := hex.EncodeToString(leaf)
		if gotHex != entry.ExpectedLeafHashHex {
			t.Fatalf("leaf %d hash=%s, want %s", i, gotHex, entry.ExpectedLeafHashHex)
		}
		leaves = append(leaves, leaf)
	}

	if got0 := hex.EncodeToString(leaves[0]); got0 != mv.ExpectedLeafHash0 {
		t.Fatalf("leaf_hash_0=%s, want %s", got0, mv.ExpectedLeafHash0)
	}

	root := merkleRootHash(leaves)
	if gotRootHex := hex.EncodeToString(root); gotRootHex != mv.ExpectedRootHashHex {
		t.Fatalf("root_hash_hex=%s, want %s", gotRootHex, mv.ExpectedRootHashHex)
	}
	if gotRootB64 := base64.StdEncoding.EncodeToString(root); gotRootB64 != mv.ExpectedRootHashB64 {
		t.Fatalf("root_hash_b64=%s, want %s", gotRootB64, mv.ExpectedRootHashB64)
	}
	if gotCheckpoint := formatC2SPCheckpoint(mv.Origin, mv.TreeSize, root); gotCheckpoint != mv.ExpectedC2SPCheckpoint {
		t.Fatalf("c2sp checkpoint=%q, want %q", gotCheckpoint, mv.ExpectedC2SPCheckpoint)
	}
}

func TestWave4SecurityHardening(t *testing.T) {
	// Dangling empty port rejection and uppercase host normalization.
	for _, bad := range []string{
		"http://127.0.0.1:",
		"http://[::1]:",
		"https://relay.example.org:",
		"http://127.0.0.1:0",
		"http://127.0.0.1:080",
		"http://127.0.0.1:99999",
		"http://[::1%25lo0]:8788",
	} {
		if _, _, err := validateOrigin(bad); err == nil {
			t.Fatalf("validateOrigin(%q) succeeded, want error", bad)
		}
	}
	norm, _, err := validateOrigin("http://LOCALHOST:8788/")
	if err != nil {
		t.Fatalf("validateOrigin uppercase localhost: %v", err)
	}
	if norm != "http://localhost:8788" {
		t.Fatalf("normalized=%q, want http://localhost:8788", norm)
	}

	// Transport disables ambient HTTP proxy and cookies and sets default timeout.
	c := newNoRedirectClient(nil)
	if c.Timeout != defaultTimeout {
		t.Fatalf("Timeout=%v, want %v", c.Timeout, defaultTimeout)
	}
	if c.Jar != nil {
		t.Fatalf("expected nil Jar")
	}
	tr, ok := c.Transport.(*http.Transport)
	if !ok || tr.Proxy != nil {
		t.Fatalf("expected Transport with Proxy == nil, got %T (Proxy=%v)", c.Transport, tr)
	}

	// Reject non-positive --timeout in CLI.
	var stdout, stderr bytes.Buffer
	if code := runCLI([]string{"--origin", "http://127.0.0.1:8788", "--timeout", "0s"}, &stdout, &stderr); code != 2 {
		t.Fatalf("zero timeout exit code=%d, want 2", code)
	}
	stderr.Reset()
	if code := runCLI([]string{"--origin", "http://127.0.0.1:8788", "--timeout", "-1s"}, &stdout, &stderr); code != 2 {
		t.Fatalf("negative timeout exit code=%d, want 2", code)
	}

	// Strict JSON rejects duplicate keys, trailing tokens, uppercase keys, non-object, invalid UTF-8.
	var out map[string]any
	for _, bad := range [][]byte{
		[]byte(`{"a":1,"a":2}`),
		[]byte(`{"a":1}{"b":2}`),
		[]byte(`{"Profile":"x"}`),
		[]byte(`{"nested":{"Upper":1}}`),
		[]byte(`null`),
		[]byte(`[]`),
		{0xff, 0xfe},
	} {
		if err := decodeStrictJSONObject(bad, &out); err == nil {
			t.Fatalf("decodeStrictJSONObject(%q) succeeded, want error", string(bad))
		}
	}

	// Quoted comma in Cache-Control must not spoof no-store; duplicate headers must fail.
	if headerHasNoStore(`ext="a, no-store"`) || headerHasNoStore(`ext="unclosed, no-store`) {
		t.Fatalf("quoted no-store unexpectedly matched")
	}
	dupCT := http.Header{
		"Cache-Control":          []string{"no-store"},
		"X-Content-Type-Options": []string{"nosniff"},
		"Content-Type":           []string{"application/json", "text/plain"},
	}
	if err := assertResponseHeaders(dupCT, "application/json", "dup-ct"); err == nil {
		t.Fatalf("assertResponseHeaders accepted duplicate Content-Type")
	}
	dupCTO := http.Header{
		"Cache-Control":          []string{"no-store"},
		"X-Content-Type-Options": []string{"nosniff", "nosniff"},
		"Content-Type":           []string{"application/json"},
	}
	if err := assertResponseHeaders(dupCTO, "application/json", "dup-cto"); err == nil {
		t.Fatalf("assertResponseHeaders accepted duplicate X-Content-Type-Options")
	}

	// Security headers allow multi-directive Cache-Control and media-type parameters.
	h := http.Header{
		"Cache-Control":          []string{"private, NO-STORE, max-age=0"},
		"X-Content-Type-Options": []string{"NoSniff"},
		"Content-Type":           []string{"application/json; charset=utf-8"},
	}
	if err := assertResponseHeaders(h, "application/json", "multi-header"); err != nil {
		t.Fatalf("assertResponseHeaders rejected valid multi-directive headers: %v", err)
	}
	badCT := http.Header{
		"Cache-Control":          []string{"no-store"},
		"X-Content-Type-Options": []string{"nosniff"},
		"Content-Type":           []string{"application/json-evil"},
	}
	if err := assertResponseHeaders(badCT, "application/json", "bad-ct"); err == nil {
		t.Fatalf("assertResponseHeaders accepted application/json-evil")
	}

	// verifyConsistencyProof rejects short/invalid 32-byte roots and proof nodes.
	short := []byte{1, 2, 3}
	valid32 := make([]byte, 32)
	if verifyConsistencyProof(1, 2, short, valid32, [][]byte{valid32}) {
		t.Fatalf("accepted short firstRoot")
	}
	if verifyConsistencyProof(1, 2, valid32, short, [][]byte{valid32}) {
		t.Fatalf("accepted short secondRoot")
	}
	if verifyConsistencyProof(1, 2, valid32, valid32, [][]byte{short}) {
		t.Fatalf("accepted short proof node")
	}

	// safeBodySnippet truncates oversized output and quotes control chars.
	snippet := safeBodySnippet(bytes.Repeat([]byte("x"), maxSnippetBytes+50))
	if !strings.Contains(snippet, "...(truncated)") {
		t.Fatalf("expected truncated snippet, got %s", snippet)
	}
	euroBody := append(bytes.Repeat([]byte("a"), maxSnippetBytes-1), []byte("€tail")...)
	euroSnippet := safeBodySnippet(euroBody)
	if !utf8.ValidString(euroSnippet) {
		t.Fatalf("multibyte truncation produced invalid UTF-8: %s", euroSnippet)
	}

	// Missing security headers on step 2+ must fail.
	t.Run("missing_security_headers_step_2", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, omitSecondStepSecHeader: true})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "hdr2"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "Cache-Control") {
			t.Fatalf("expected Cache-Control error on step 2, got: %v", err)
		}
	})

	// Tampered consumed key-package blob_b64 must fail.
	t.Run("tampered_consumed_blob", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, tamperConsumedBlob: true})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "tkp"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "blob_b64 mismatch") {
			t.Fatalf("expected consumed blob_b64 mismatch, got: %v", err)
		}
	})

	// Tampered envelope blob_b64 must fail.
	t.Run("tampered_envelope_blob", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, tamperEnvelopeBlob: true})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "tenv"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "blob_b64 does not match") {
			t.Fatalf("expected envelope blob_b64 mismatch, got: %v", err)
		}
	})

	// Tampered envelope blob_sha256 must fail.
	t.Run("tampered_envelope_sha256", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, tamperEnvelopeSHA: true})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "tsha"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "blob_sha256 mismatch") {
			t.Fatalf("expected envelope blob_sha256 mismatch, got: %v", err)
		}
	})

	// Tampered welcome blob_b64 must fail.
	t.Run("tampered_welcome_blob", func(t *testing.T) {
		srv := newMockRelay(t, mockRelayOptions{writesEnabled: true, tamperWelcomeBlob: true})
		defer srv.Close()
		_, err := runSmoke(smokeConfig{Origin: srv.URL, Prefix: "twel"}, srv.Client())
		if err == nil || !strings.Contains(err.Error(), "welcome 0") {
			t.Fatalf("expected welcome blob mismatch, got: %v", err)
		}
	})
}
