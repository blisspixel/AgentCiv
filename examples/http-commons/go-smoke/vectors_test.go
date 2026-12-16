package main

import (
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/base32"
	"encoding/base64"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"math/big"
	"math/bits"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
)

type pqPreimageVectors struct {
	Format          string `json:"format"`
	KeyIDAndShortFP []struct {
		ID              string `json:"id"`
		Alg             string `json:"alg"`
		PubkeyLen       int    `json:"pubkey_len"`
		PubkeyB64       string `json:"pubkey_b64"`
		ExpectedKeyID   string `json:"expected_key_id"`
		ExpectedShortFP string `json:"expected_short_fp"`
	} `json:"key_id_and_short_fp"`
	BBSPreimageV1 struct {
		Domain                 string `json:"domain"`
		Method                 string `json:"method"`
		CanonicalOrigin        string `json:"canonical_origin"`
		Path                   string `json:"path"`
		KeyID                  string `json:"key_id"`
		Alg                    string `json:"alg"`
		TS                     int64  `json:"ts"`
		Nonce                  string `json:"nonce"`
		RawBodyUTF8            string `json:"raw_body_utf8"`
		ExpectedRawBodySHA256  string `json:"expected_raw_body_sha256"`
		ExpectedPreimageUTF8   string `json:"expected_preimage_utf8"`
		ExpectedPreimageSHA256 string `json:"expected_preimage_sha256"`
		HashcashPoW            struct {
			ChallengeToken       string `json:"challenge_token"`
			BindingID            string `json:"binding_id"`
			DifficultyBits       int    `json:"difficulty_bits"`
			PoWNonce             string `json:"pow_nonce"`
			ExpectedValid        bool   `json:"expected_valid"`
			ExpectedDigestSHA256 string `json:"expected_digest_sha256"`
			MutatedPoWNonce      string `json:"mutated_pow_nonce"`
			ExpectedMutatedValid bool   `json:"expected_mutated_valid"`
		} `json:"hashcash_pow"`
	} `json:"bbs_preimage_v1"`
	ArchiveSealV1 struct {
		Domain                 string `json:"domain"`
		BundleSHA256           string `json:"bundle_sha256"`
		RootDigestSHA256       string `json:"root_digest_sha256"`
		Alg                    string `json:"alg"`
		KeyID                  string `json:"key_id"`
		SealedAt               string `json:"sealed_at"`
		ExpectedPreimageUTF8   string `json:"expected_preimage_utf8"`
		ExpectedPreimageSHA256 string `json:"expected_preimage_sha256"`
	} `json:"archive_seal_v1"`
	PeerReferralV1 struct {
		Domain   string `json:"domain"`
		Referral struct {
			ReferralID       string `json:"referral_id"`
			ContentTrust     string `json:"content_trust"`
			OutsideSystems   string `json:"outside_systems"`
			WorldID          string `json:"world_id"`
			Profile          string `json:"profile"`
			EndpointURL      string `json:"endpoint_url"`
			RetentionSeconds uint64 `json:"retention_seconds"`
			IssuedAt         string `json:"issued_at"`
			ExpiresAt        string `json:"expires_at"`
			Alg              string `json:"alg"`
			ReferrerKeyID    string `json:"referrer_key_id"`
		} `json:"referral"`
		ExpectedPreimageUTF8   string `json:"expected_preimage_utf8"`
		ExpectedPreimageSHA256 string `json:"expected_preimage_sha256"`
	} `json:"peer_referral_v1"`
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

type signedRequestVectors struct {
	Format string `json:"format"`
	Host   struct {
		World           string `json:"world"`
		CanonicalOrigin string `json:"canonical_origin"`
	} `json:"host"`
	Keys []struct {
		Name            string `json:"name"`
		Alg             string `json:"alg"`
		SeedHex         string `json:"seed_hex"`
		PublicKeyB64    string `json:"public_key_b64"`
		PublicKeySHA256 string `json:"public_key_sha256"`
		KeyID           string `json:"key_id"`
	} `json:"keys"`
	Cases []struct {
		ID     string `json:"id"`
		Signer *struct {
			Key                  string `json:"key"`
			Alg                  string `json:"alg"`
			KeyID                string `json:"key_id"`
			RawBodySHA256        string `json:"raw_body_sha256"`
			SignedPreimageUTF8   string `json:"signed_preimage_utf8"`
			SignedPreimageSHA256 string `json:"signed_preimage_sha256"`
			SignatureB64         string `json:"signature_b64"`
		} `json:"signer"`
		Request struct {
			Method   string     `json:"method"`
			Target   string     `json:"target"`
			Headers  [][]string `json:"headers"`
			BodyUTF8 string     `json:"body_utf8"`
		} `json:"request"`
		HostPreimageUTF8 string `json:"host_preimage_utf8"`
		Expected         struct {
			Valid  bool   `json:"valid"`
			Reason string `json:"reason"`
		} `json:"expected"`
	} `json:"cases"`
}

func keyFingerprint(alg string, pubkey []byte) [32]byte {
	h := sha256.New()
	h.Write([]byte(alg))
	h.Write([]byte(":"))
	h.Write(pubkey)
	var out [32]byte
	copy(out[:], h.Sum(nil))
	return out
}

func leadingZeroBits(digest [32]byte) int {
	total := 0
	for _, b := range digest {
		if b == 0 {
			total += 8
			continue
		}
		total += bits.LeadingZeros8(b)
		break
	}
	return total
}

func merkleLeafHash(eventID string, sequence uint64, timestamp string, originalRecordSHA256 []byte) [32]byte {
	h := sha256.New()
	h.Write([]byte{0x00})
	h.Write([]byte("agentciv-merkle-leaf/0.1\x00"))
	var buf [8]byte
	binary.BigEndian.PutUint64(buf[:], uint64(len(eventID)))
	h.Write(buf[:])
	h.Write([]byte(eventID))
	binary.BigEndian.PutUint64(buf[:], sequence)
	h.Write(buf[:])
	binary.BigEndian.PutUint64(buf[:], uint64(len(timestamp)))
	h.Write(buf[:])
	h.Write([]byte(timestamp))
	h.Write(originalRecordSHA256)
	var out [32]byte
	copy(out[:], h.Sum(nil))
	return out
}

func merkleNodeHash(left, right [32]byte) [32]byte {
	h := sha256.New()
	h.Write([]byte{0x01})
	h.Write(left[:])
	h.Write(right[:])
	var out [32]byte
	copy(out[:], h.Sum(nil))
	return out
}

func merkleRootHash(leaves [][32]byte) [32]byte {
	switch len(leaves) {
	case 0:
		return sha256.Sum256(nil)
	case 1:
		return leaves[0]
	default:
		k := 1 << (bits.Len(uint(len(leaves)-1)) - 1)
		left := merkleRootHash(leaves[:k])
		right := merkleRootHash(leaves[k:])
		return merkleNodeHash(left, right)
	}
}

func TestCrossLanguagePQPreimageVectors(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "conformance", "vectors", "pq-preimage-vectors.json"))
	if err != nil {
		t.Fatalf("read pq-preimage-vectors.json: %v", err)
	}
	var vectors pqPreimageVectors
	if err := json.Unmarshal(raw, &vectors); err != nil {
		t.Fatalf("parse pq-preimage-vectors.json: %v", err)
	}
	if vectors.Format != "agentciv-pq-preimage-vectors/0.1" {
		t.Fatalf("unexpected vector format: %q", vectors.Format)
	}

	b32Lower := base32.StdEncoding.WithPadding(base32.NoPadding)
	for _, item := range vectors.KeyIDAndShortFP {
		pubkey, err := base64.StdEncoding.DecodeString(item.PubkeyB64)
		if err != nil {
			t.Fatalf("%s: decode pubkey: %v", item.ID, err)
		}
		if len(pubkey) != item.PubkeyLen {
			t.Fatalf("%s: pubkey len = %d, want %d", item.ID, len(pubkey), item.PubkeyLen)
		}
		fp := keyFingerprint(item.Alg, pubkey)
		gotKeyID := hex.EncodeToString(fp[:])
		if gotKeyID != item.ExpectedKeyID {
			t.Fatalf("%s: key_id = %s, want %s", item.ID, gotKeyID, item.ExpectedKeyID)
		}
		gotShortFP := strings.ToLower(b32Lower.EncodeToString(fp[:]))[:12]
		if gotShortFP != item.ExpectedShortFP {
			t.Fatalf("%s: short_fp = %s, want %s", item.ID, gotShortFP, item.ExpectedShortFP)
		}
	}

	bbs := vectors.BBSPreimageV1
	bodyDigest := sha256.Sum256([]byte(bbs.RawBodyUTF8))
	gotBodyHex := hex.EncodeToString(bodyDigest[:])
	if gotBodyHex != bbs.ExpectedRawBodySHA256 {
		t.Fatalf("bbs raw_body_sha256 = %s, want %s", gotBodyHex, bbs.ExpectedRawBodySHA256)
	}
	bbsPreimage := strings.Join([]string{
		bbs.Domain,
		bbs.Method,
		bbs.CanonicalOrigin,
		bbs.Path,
		bbs.KeyID,
		bbs.Alg,
		strconv.FormatInt(bbs.TS, 10),
		bbs.Nonce,
		gotBodyHex,
	}, "\n")
	if bbsPreimage != bbs.ExpectedPreimageUTF8 {
		t.Fatalf("bbs preimage mismatch:\ngot:  %q\nwant: %q", bbsPreimage, bbs.ExpectedPreimageUTF8)
	}
	bbsPreimageHash := sha256.Sum256([]byte(bbsPreimage))
	if got := hex.EncodeToString(bbsPreimageHash[:]); got != bbs.ExpectedPreimageSHA256 {
		t.Fatalf("bbs preimage sha256 = %s, want %s", got, bbs.ExpectedPreimageSHA256)
	}

	pow := bbs.HashcashPoW
	powDigest := sha256.Sum256([]byte(pow.ChallengeToken + ":" + pow.BindingID + ":" + pow.PoWNonce))
	if got := hex.EncodeToString(powDigest[:]); got != pow.ExpectedDigestSHA256 {
		t.Fatalf("pow digest = %s, want %s", got, pow.ExpectedDigestSHA256)
	}
	if gotValid := leadingZeroBits(powDigest) >= pow.DifficultyBits; gotValid != pow.ExpectedValid {
		t.Fatalf("pow valid = %v, want %v", gotValid, pow.ExpectedValid)
	}
	mutatedDigest := sha256.Sum256([]byte(pow.ChallengeToken + ":" + pow.BindingID + ":" + pow.MutatedPoWNonce))
	if gotMutated := leadingZeroBits(mutatedDigest) >= pow.DifficultyBits; gotMutated != pow.ExpectedMutatedValid {
		t.Fatalf("mutated pow valid = %v, want %v", gotMutated, pow.ExpectedMutatedValid)
	}

	seal := vectors.ArchiveSealV1
	sealPreimage := strings.Join([]string{
		seal.Domain,
		seal.BundleSHA256,
		seal.RootDigestSHA256,
		seal.Alg,
		seal.KeyID,
		seal.SealedAt,
	}, "\n") + "\n"
	if sealPreimage != seal.ExpectedPreimageUTF8 {
		t.Fatalf("archive seal preimage mismatch:\ngot:  %q\nwant: %q", sealPreimage, seal.ExpectedPreimageUTF8)
	}
	sealHash := sha256.Sum256([]byte(sealPreimage))
	if got := hex.EncodeToString(sealHash[:]); got != seal.ExpectedPreimageSHA256 {
		t.Fatalf("archive seal sha256 = %s, want %s", got, seal.ExpectedPreimageSHA256)
	}

	ref := vectors.PeerReferralV1
	r := ref.Referral
	refPreimage := strings.Join([]string{
		ref.Domain,
		r.ReferralID,
		r.ContentTrust,
		r.OutsideSystems,
		r.WorldID,
		r.Profile,
		r.EndpointURL,
		strconv.FormatUint(r.RetentionSeconds, 10),
		r.IssuedAt,
		r.ExpiresAt,
		r.Alg,
		r.ReferrerKeyID,
	}, "\n") + "\n"
	if refPreimage != ref.ExpectedPreimageUTF8 {
		t.Fatalf("peer referral preimage mismatch:\ngot:  %q\nwant: %q", refPreimage, ref.ExpectedPreimageUTF8)
	}
	refHash := sha256.Sum256([]byte(refPreimage))
	if got := hex.EncodeToString(refHash[:]); got != ref.ExpectedPreimageSHA256 {
		t.Fatalf("peer referral sha256 = %s, want %s", got, ref.ExpectedPreimageSHA256)
	}

	m := vectors.MerkleRFC9162
	if uint64(len(m.Leaves)) != m.TreeSize {
		t.Fatalf("merkle leaf count = %d, want %d", len(m.Leaves), m.TreeSize)
	}
	leaves := make([][32]byte, 0, len(m.Leaves))
	for _, entry := range m.Leaves {
		orig, err := hex.DecodeString(entry.OriginalRecordSHA256)
		if err != nil || len(orig) != 32 {
			t.Fatalf("invalid original_record_sha256 %q", entry.OriginalRecordSHA256)
		}
		leaf := merkleLeafHash(entry.EventID, entry.Sequence, entry.Timestamp, orig)
		if got := hex.EncodeToString(leaf[:]); got != entry.ExpectedLeafHashHex {
			t.Fatalf("leaf %s hash = %s, want %s", entry.EventID, got, entry.ExpectedLeafHashHex)
		}
		leaves = append(leaves, leaf)
	}
	if got := hex.EncodeToString(leaves[0][:]); got != m.ExpectedLeafHash0 {
		t.Fatalf("leaf[0] = %s, want %s", got, m.ExpectedLeafHash0)
	}
	root := merkleRootHash(leaves)
	if got := hex.EncodeToString(root[:]); got != m.ExpectedRootHashHex {
		t.Fatalf("merkle root hex = %s, want %s", got, m.ExpectedRootHashHex)
	}
	rootB64 := base64.StdEncoding.EncodeToString(root[:])
	if rootB64 != m.ExpectedRootHashB64 {
		t.Fatalf("merkle root b64 = %s, want %s", rootB64, m.ExpectedRootHashB64)
	}
	checkpoint := fmt.Sprintf("%s\n%d\n%s\n", m.Origin, m.TreeSize, rootB64)
	if checkpoint != m.ExpectedC2SPCheckpoint {
		t.Fatalf("c2sp checkpoint mismatch:\ngot:  %q\nwant: %q", checkpoint, m.ExpectedC2SPCheckpoint)
	}
}

func reverseBytes(in []byte) []byte {
	out := make([]byte, len(in))
	for i := range in {
		out[i] = in[len(in)-1-i]
	}
	return out
}

func TestCrossLanguageSignedRequestEd25519Vectors(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "conformance", "vectors", "signed-request-vectors.json"))
	if err != nil {
		t.Fatalf("read signed-request-vectors.json: %v", err)
	}
	var vectors signedRequestVectors
	if err := json.Unmarshal(raw, &vectors); err != nil {
		t.Fatalf("parse signed-request-vectors.json: %v", err)
	}
	if vectors.Format != "agentciv-signed-request-vectors/0.1" {
		t.Fatalf("unexpected format: %q", vectors.Format)
	}

	pubkeys := make(map[string][]byte, len(vectors.Keys))
	keyAlgs := make(map[string]string, len(vectors.Keys))
	for _, key := range vectors.Keys {
		pk, err := base64.StdEncoding.DecodeString(key.PublicKeyB64)
		if err != nil {
			t.Fatalf("%s: decode pubkey: %v", key.Name, err)
		}
		pkSHA := sha256.Sum256(pk)
		if got := hex.EncodeToString(pkSHA[:]); got != key.PublicKeySHA256 {
			t.Fatalf("%s: public_key_sha256 = %s, want %s", key.Name, got, key.PublicKeySHA256)
		}
		fp := keyFingerprint(key.Alg, pk)
		if got := hex.EncodeToString(fp[:]); got != key.KeyID {
			t.Fatalf("%s: key_id = %s, want %s", key.Name, got, key.KeyID)
		}
		if key.Alg == "ed25519" {
			seed, err := hex.DecodeString(key.SeedHex)
			if err != nil || len(seed) != ed25519.SeedSize {
				t.Fatalf("%s: invalid seed", key.Name)
			}
			derived := ed25519.NewKeyFromSeed(seed).Public().(ed25519.PublicKey)
			if base64.StdEncoding.EncodeToString(derived) != key.PublicKeyB64 {
				t.Fatalf("%s: derived Ed25519 public key mismatch", key.Name)
			}
		}
		pubkeys[key.Name] = pk
		keyAlgs[key.Name] = key.Alg
	}

	ed25519L, _ := new(big.Int).SetString("7237005577332262213973186563042994240857116359379907606001950938285454250989", 10)
	verifiedValid := 0
	verifiedInvalid := 0
	for _, tc := range vectors.Cases {
		if tc.Signer == nil {
			continue
		}
		headers := make(map[string]string, len(tc.Request.Headers))
		for _, pair := range tc.Request.Headers {
			if len(pair) == 2 {
				headers[pair[0]] = pair[1]
			}
		}
		if tc.HostPreimageUTF8 != "" {
			bodyHash := sha256.Sum256([]byte(tc.Request.BodyUTF8))
			rebuilt := strings.Join([]string{
				"agentciv-commons-req-v1",
				tc.Request.Method,
				vectors.Host.CanonicalOrigin,
				vectors.Host.World,
				tc.Request.Target,
				headers["X-AgentCiv-Key-Id"],
				headers["X-AgentCiv-Alg"],
				headers["X-AgentCiv-Ts"],
				headers["X-AgentCiv-Nonce"],
				hex.EncodeToString(bodyHash[:]),
			}, "\n")
			if rebuilt != tc.HostPreimageUTF8 {
				t.Fatalf("%s: host preimage mismatch", tc.ID)
			}
		}

		if keyAlgs[tc.Signer.Key] != "ed25519" || headers["X-AgentCiv-Alg"] != "ed25519" {
			continue
		}
		if !tc.Expected.Valid && tc.Expected.Reason != "signature_invalid" {
			continue
		}
		sig, err := base64.StdEncoding.DecodeString(headers["X-AgentCiv-Sig"])
		if err != nil || len(sig) != ed25519.SignatureSize {
			t.Fatalf("%s: decode signature failed", tc.ID)
		}
		pk := ed25519.PublicKey(pubkeys[tc.Signer.Key])
		got := ed25519.Verify(pk, []byte(tc.HostPreimageUTF8), sig)
		if got != tc.Expected.Valid {
			t.Fatalf("%s: ed25519.Verify = %v, want %v", tc.ID, got, tc.Expected.Valid)
		}
		if tc.Expected.Valid {
			verifiedValid++
			// Confirm Go's Ed25519 verifier refuses non-canonical S = s + L.
			sInt := new(big.Int).SetBytes(reverseBytes(sig[32:64]))
			nonCanonical := new(big.Int).Add(sInt, ed25519L)
			if nonCanonical.BitLen() <= 256 {
				var mutated [ed25519.SignatureSize]byte
				copy(mutated[:32], sig[:32])
				sBE := nonCanonical.FillBytes(make([]byte, 32))
				copy(mutated[32:], reverseBytes(sBE))
				if ed25519.Verify(pk, []byte(tc.HostPreimageUTF8), mutated[:]) {
					t.Fatalf("%s: non-canonical S unexpectedly verified", tc.ID)
				}
			}
		} else {
			verifiedInvalid++
		}
	}
	if verifiedValid == 0 || verifiedInvalid == 0 {
		t.Fatalf("expected both valid (%d) and invalid (%d) Ed25519 cases", verifiedValid, verifiedInvalid)
	}
}
