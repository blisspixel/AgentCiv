use crate::town_square::{
    self, Algorithm, ChallengeAction, GatedOperation, OperatingConfig, TierCache, TownSquareError,
    TownSquareStore,
};
use crate::{Binding, Database, Problem};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cell::Cell;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use worker::wasm_bindgen;
use worker::wasm_bindgen::prelude::wasm_bindgen as wasm_bindgen_attr;
use worker::wasm_bindgen_futures::JsFuture;
use worker::{
    Context, DurableObject, Env, Method, Request, Response, Result, SqlStorage, SqlStorageValue,
    State, durable_object, event,
};

// The inline JavaScript below embeds the RFC 10073 Appendix E test case
// id-MLDSA65-Ed25519-SHA512 for the composite self-check. Those values are
// Copyright (c) 2026 IETF Trust and the persons identified as the document
// authors. All rights reserved. They are used under this license:
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions are met:
// (1) Redistributions of source code must retain the above copyright notice,
// this list of conditions and the following disclaimer. (2) Redistributions in
// binary form must reproduce the above copyright notice, this list of
// conditions and the following disclaimer in the documentation and/or other
// materials provided with the distribution. (3) Neither the name of Internet
// Society, IETF or IETF Trust, nor the names of specific contributors, may be
// used to endorse or promote products derived from this software without
// specific prior written permission. THIS SOFTWARE IS PROVIDED BY THE
// COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED
// WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO
// EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT,
// INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
// (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
// LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND
// ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
// THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
#[wasm_bindgen_attr(inline_js = r#"
export function ts_random_bytes(len) {
    const out = new Uint8Array(len);
    crypto.getRandomValues(out);
    return out;
}
export async function ts_verify_sig(algName, pubkeyBytes, sigBytes, preimageBytes) {
    try {
        const pk = new Uint8Array(pubkeyBytes);
        const sig = new Uint8Array(sigBytes);
        const msg = new Uint8Array(preimageBytes);
        const alg = { name: algName };
        const format = algName === "ML-DSA-65" ? "raw-public" : "raw";
        const key = await crypto.subtle.importKey(format, pk, alg, false, ["verify"]);
        return Boolean(await crypto.subtle.verify(alg, key, sig, msg));
    } catch (_) {
        return false;
    }
}
export async function ts_ml_dsa_65_kat() {
    try {
        const alg = { name: "ML-DSA-65" };
        const kp = await crypto.subtle.generateKey(alg, true, ["sign", "verify"]);
        const rawPub = new Uint8Array(await crypto.subtle.exportKey("raw-public", kp.publicKey));
        if (rawPub.length !== 1952) {
            return false;
        }
        const imported = await crypto.subtle.importKey("raw-public", rawPub, alg, false, ["verify"]);
        const msg = new TextEncoder().encode("agentciv-bbs-v1:ml-dsa-65-kat");
        const sig = new Uint8Array(await crypto.subtle.sign(alg, kp.privateKey, msg));
        if (sig.length !== 3309) {
            return false;
        }
        const ok = await crypto.subtle.verify(alg, imported, sig, msg);
        if (!ok) {
            return false;
        }
        const mutated = new Uint8Array(sig);
        mutated[0] ^= 0x01;
        const bad = await crypto.subtle.verify(alg, imported, mutated, msg);
        return bad === false;
    } catch (_) {
        return false;
    }
}
// Run schema statements in one Durable Object storage transaction: all of
// them apply or, if one throws, none do. Returns whether they applied.
export function ts_transaction_sync(state, statementsJson) {
    try {
        const statements = JSON.parse(statementsJson);
        state.storage.transactionSync(() => {
            for (const statement of statements) {
                state.storage.sql.exec(statement);
            }
        });
        return true;
    } catch (_) {
        return false;
    }
}

// Run one logical write in one Durable Object storage transaction. `run`
// issues its statements through state.storage.sql.exec and returns whether to
// keep them. transactionSync rolls back when its callback throws, so a false
// return becomes a throw. Returns whether the transaction committed.
export function ts_atomic(state, run) {
    try {
        state.storage.transactionSync(() => {
            if (!run()) {
                throw new Error("rollback");
            }
        });
        return true;
    } catch (_) {
        return false;
    }
}

// ed25519+ml-dsa-65: RFC 10073 id-MLDSA65-Ed25519-SHA512 with an empty
// application context. M' = Prefix || Label || len(ctx) || ctx || SHA-512(M).
// The ML-DSA-65 component signs M' with FIPS 204 context = Label, the Ed25519
// component signs M', and both must verify. The key and the signature are the
// ML-DSA-65 part followed by the Ed25519 part.
const COMPOSITE_PREFIX = new TextEncoder().encode("CompositeAlgorithmSignatures2025");
const COMPOSITE_LABEL = new TextEncoder().encode("COMPSIG-MLDSA65-Ed25519-SHA512");
const ML_DSA_65_PUBLIC_KEY_BYTES = 1952;
const ML_DSA_65_SIGNATURE_BYTES = 3309;
const COMPOSITE_PUBLIC_KEY_BYTES = 1984;
const COMPOSITE_SIGNATURE_BYTES = 3373;
const NO_CONTEXT = new Uint8Array(0);

function fromHex(hex) {
    const out = new Uint8Array(hex.length / 2);
    for (let i = 0; i < out.length; i++) {
        out[i] = parseInt(hex.slice(2 * i, 2 * i + 2), 16);
    }
    return out;
}

function fromBase64(text) {
    return Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
}

// The Ed25519 group order L, little-endian.
const ED25519_ORDER = fromHex("edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010");
// Every 32-byte encoding, sign bit ignored, whose y coordinate reduced modulo
// p belongs to a point of order 1, 2, 4, or 8: y = 0, 1, p - 1, the two
// order-8 values, and the non-canonical y = p and p + 1.
const ED25519_SMALL_ORDER = [
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0100000000000000000000000000000000000000000000000000000000000000",
    "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
    "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
    "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    "edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    "eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
].map(fromHex);

function ed25519SmallOrder(encoding) {
    return ED25519_SMALL_ORDER.some((blocked) => {
        for (let i = 0; i < 31; i++) {
            if (encoding[i] !== blocked[i]) {
                return false;
            }
        }
        return (encoding[31] & 0x7f) === blocked[31];
    });
}

// What strict Ed25519 refuses beyond the verification equation, as
// ed25519-dalek verify_strict does: a small-order public key or R, or S >= L.
export function ts_ed25519_strict(publicKey, signature) {
    const pk = new Uint8Array(publicKey);
    const sig = new Uint8Array(signature);
    if (pk.length !== 32 || sig.length !== 64) {
        return false;
    }
    if (ed25519SmallOrder(pk) || ed25519SmallOrder(sig.subarray(0, 32))) {
        return false;
    }
    for (let i = 31; i >= 0; i--) {
        if (sig[32 + i] !== ED25519_ORDER[i]) {
            return sig[32 + i] < ED25519_ORDER[i];
        }
    }
    return false;
}

async function compositeRepresentative(message, applicationContext) {
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-512", message));
    const out = new Uint8Array(COMPOSITE_PREFIX.length + COMPOSITE_LABEL.length + 1 + applicationContext.length + digest.length);
    let offset = 0;
    for (const part of [COMPOSITE_PREFIX, COMPOSITE_LABEL, Uint8Array.of(applicationContext.length), applicationContext, digest]) {
        out.set(part, offset);
        offset += part.length;
    }
    return out;
}

async function mlDsa65Verify(publicKey, signature, message, context) {
    const key = await crypto.subtle.importKey("raw-public", publicKey, { name: "ML-DSA-65" }, false, ["verify"]);
    const alg = context.length === 0 ? { name: "ML-DSA-65" } : { name: "ML-DSA-65", context };
    return Boolean(await crypto.subtle.verify(alg, key, signature, message));
}

async function ed25519Verify(publicKey, signature, message) {
    const key = await crypto.subtle.importKey("raw", publicKey, { name: "Ed25519" }, false, ["verify"]);
    return Boolean(await crypto.subtle.verify({ name: "Ed25519" }, key, signature, message));
}

async function compositeVerify(publicKey, signature, message, applicationContext) {
    try {
        if (publicKey.length !== COMPOSITE_PUBLIC_KEY_BYTES || signature.length !== COMPOSITE_SIGNATURE_BYTES) {
            return false;
        }
        const edKey = publicKey.subarray(ML_DSA_65_PUBLIC_KEY_BYTES);
        const edSignature = signature.subarray(ML_DSA_65_SIGNATURE_BYTES);
        if (!ts_ed25519_strict(edKey, edSignature)) {
            return false;
        }
        const representative = await compositeRepresentative(message, applicationContext);
        if (!(await ed25519Verify(edKey, edSignature, representative))) {
            return false;
        }
        return await mlDsa65Verify(
            publicKey.subarray(0, ML_DSA_65_PUBLIC_KEY_BYTES),
            signature.subarray(0, ML_DSA_65_SIGNATURE_BYTES),
            representative,
            COMPOSITE_LABEL,
        );
    } catch (_) {
        return false;
    }
}

export async function ts_verify_composite(pubkeyBytes, sigBytes, preimageBytes) {
    return compositeVerify(new Uint8Array(pubkeyBytes), new Uint8Array(sigBytes), new Uint8Array(preimageBytes), NO_CONTEXT);
}

// RFC 10073 Appendix E, test case id-MLDSA65-Ed25519-SHA512. Copyright (c)
// 2026 IETF Trust and the persons identified as the document authors. All
// rights reserved. The license is reproduced in cloudflare.rs above this block.
const APPENDIX_E_COMPOSITE_PK =
    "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";
const APPENDIX_E_COMPOSITE_S =
    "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" +
    "EHLedwNnzpChbu/EjLW1gNehm0bSGvlKBQ==";
const APPENDIX_E_COMPOSITE_S_WITH_CONTEXT =
    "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" +
    "9GUFZApaQDL09qlDv33xnH83QYFqsx1iAw==";
const APPENDIX_E_M =
    "VGhlIHF1aWNrIGJyb3duIGZveCBqdW1wcyBvdmVyIHRoZSBsYXp5IGRvZy4=";
const APPENDIX_E_CTX =
    "VGhlIGxldGhhcmdpYywgY29sb3JsZXNzIGRvZyBzYXQgYmVuZWF0aCB0aGUgZW5lcmdldGlj" +
    "LCBzdGF0aW9uYXJ5IGZveC4=";

function flipped(bytes, index) {
    const out = new Uint8Array(bytes);
    out[index] ^= 0x01;
    return out;
}

// Known-answer self-check, run once per isolate before the composite is
// advertised or accepted. Every case goes through the same functions that
// verify requests. `ml_dsa_context_honored` is false if the runtime ignores,
// rejects, or misapplies a non-empty FIPS 204 context.
export async function ts_composite_self_check() {
    const cases = {};
    async function expect(name, wanted, check) {
        let got = null;
        try {
            got = await check();
        } catch (_) {
            got = null;
        }
        cases[name] = got === wanted;
    }
    const pk = fromBase64(APPENDIX_E_COMPOSITE_PK);
    const s = fromBase64(APPENDIX_E_COMPOSITE_S);
    const sWithContext = fromBase64(APPENDIX_E_COMPOSITE_S_WITH_CONTEXT);
    const m = fromBase64(APPENDIX_E_M);
    const ctx = fromBase64(APPENDIX_E_CTX);
    await expect("valid", true, () => compositeVerify(pk, s, m, NO_CONTEXT));
    await expect("valid_with_application_context", true, () => compositeVerify(pk, sWithContext, m, ctx));
    await expect("ml_dsa_component_altered", false, () => compositeVerify(pk, flipped(s, 0), m, NO_CONTEXT));
    await expect("ed25519_component_altered", false, () => compositeVerify(pk, flipped(s, ML_DSA_65_SIGNATURE_BYTES), m, NO_CONTEXT));
    await expect("wrong_application_context", false, () => compositeVerify(pk, sWithContext, m, NO_CONTEXT));
    const representative = await compositeRepresentative(m, NO_CONTEXT);
    const mlKey = pk.subarray(0, ML_DSA_65_PUBLIC_KEY_BYTES);
    const mlSignature = s.subarray(0, ML_DSA_65_SIGNATURE_BYTES);
    await expect("ml_dsa_with_label_context", true, () => mlDsa65Verify(mlKey, mlSignature, representative, COMPOSITE_LABEL));
    await expect("ml_dsa_without_context", false, () => mlDsa65Verify(mlKey, mlSignature, representative, NO_CONTEXT));
    const passed = Object.values(cases).every(Boolean);
    const contextHonored = cases.ml_dsa_with_label_context && cases.ml_dsa_without_context;
    return JSON.stringify({ passed, ml_dsa_context_honored: contextHonored, cases });
}
"#)]
extern "C" {
    fn ts_random_bytes(len: usize) -> worker::js_sys::Uint8Array;
    fn ts_verify_sig(
        alg_name: &str,
        pubkey_bytes: &[u8],
        sig_bytes: &[u8],
        preimage_bytes: &[u8],
    ) -> worker::js_sys::Promise;
    fn ts_ml_dsa_65_kat() -> worker::js_sys::Promise;
    fn ts_verify_composite(
        pubkey_bytes: &[u8],
        sig_bytes: &[u8],
        preimage_bytes: &[u8],
    ) -> worker::js_sys::Promise;
    fn ts_composite_self_check() -> worker::js_sys::Promise;
    fn ts_transaction_sync(state: &wasm_bindgen::JsValue, statements_json: &str) -> bool;
    fn ts_atomic(state: &wasm_bindgen::JsValue, run: &mut dyn FnMut() -> bool) -> bool;
}

/// Bring a `ts_keys` table from before `ed25519+ml-dsa-65` up to date in one
/// storage transaction, then recreate the rebuilt tables' indexes. Returns
/// whether the schema is current. Rows of this one-time rebuild are not
/// counted by the optional storage meter.
fn migrate_keys_alg(store: &TownSquareStore<'_, Sql>, state: &wasm_bindgen::JsValue) -> bool {
    match store.keys_alg_migration() {
        Ok(None) => true,
        Ok(Some(statements)) => {
            let Ok(statements_json) = serde_json::to_string(&statements) else {
                return false;
            };
            ts_transaction_sync(state, &statements_json) && store.initialize().is_ok()
        }
        Err(_) => false,
    }
}

static ML_DSA_65_KAT_OK: OnceLock<bool> = OnceLock::new();
static COMPOSITE_SELF_CHECK: OnceLock<town_square::CompositeSelfCheck> = OnceLock::new();

/// Run the RFC 10073 known-answer cases once per isolate and cache the result.
async fn composite_self_check() -> town_square::CompositeSelfCheck {
    if let Some(&check) = COMPOSITE_SELF_CHECK.get() {
        return check;
    }
    let report = JsFuture::from(ts_composite_self_check())
        .await
        .ok()
        .and_then(|val| val.as_string());
    let check = town_square::CompositeSelfCheck::from_report(report.as_deref());
    let _ = COMPOSITE_SELF_CHECK.set(check);
    check
}

/// Every runtime self-check result for this isolate, each run at most once.
async fn algorithm_checks() -> town_square::AlgorithmChecks {
    town_square::AlgorithmChecks {
        ml_dsa_65_passed: ml_dsa_65_supported().await,
        composite: composite_self_check().await,
    }
}

/// Whether `alg` passed its self-check. Ed25519 runs none, so it never waits
/// on the post-quantum checks.
async fn algorithm_accepted(alg: Algorithm) -> bool {
    match alg {
        Algorithm::Ed25519 => true,
        Algorithm::MlDsa65 => ml_dsa_65_supported().await,
        Algorithm::Ed25519MlDsa65 => composite_self_check().await.passed,
    }
}

async fn ml_dsa_65_supported() -> bool {
    if let Some(&ok) = ML_DSA_65_KAT_OK.get() {
        return ok;
    }
    let ok = JsFuture::from(ts_ml_dsa_65_kat())
        .await
        .ok()
        .and_then(|val| val.as_bool())
        .unwrap_or(false);
    let _ = ML_DSA_65_KAT_OK.set(ok);
    ok
}

async fn verify_webcrypto_signature(
    alg: Algorithm,
    pubkey_bytes: &[u8],
    sig_bytes: &[u8],
    preimage_bytes: &[u8],
) -> bool {
    if !algorithm_accepted(alg).await {
        return false;
    }
    // Strict Ed25519 in Rust before WebCrypto, whatever the runtime's own
    // Ed25519 accepts: no small-order or non-canonical key or `R`, no S >= L.
    if !town_square::strict_signature_precheck(alg, pubkey_bytes, sig_bytes) {
        return false;
    }
    let promise = match alg {
        Algorithm::Ed25519 => ts_verify_sig("Ed25519", pubkey_bytes, sig_bytes, preimage_bytes),
        Algorithm::MlDsa65 => ts_verify_sig("ML-DSA-65", pubkey_bytes, sig_bytes, preimage_bytes),
        Algorithm::Ed25519MlDsa65 => ts_verify_composite(pubkey_bytes, sig_bytes, preimage_bytes),
    };
    JsFuture::from(promise)
        .await
        .ok()
        .and_then(|val| val.as_bool())
        .unwrap_or(false)
}

fn unix_now_seconds() -> i64 {
    (worker::js_sys::Date::now() / 1000.0).floor() as i64
}

fn random_hex_16() -> String {
    let bytes = ts_random_bytes(16).to_vec();
    town_square::hex_encode_lower(&bytes)
}

fn random_uuid_v4() -> String {
    let mut bytes = ts_random_bytes(16).to_vec();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = town_square::hex_encode_lower(&bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn configured_secret(env: &Env, name: &str) -> Option<String> {
    env.secret(name)
        .or_else(|_| env.var(name))
        .ok()
        .map(|value| value.to_string())
        .filter(|value| town_square::secret_usable(value))
}

fn challenge_hmac_secret(env: &Env) -> Option<String> {
    configured_secret(env, "CHALLENGE_HMAC_SECRET")
}

fn admin_takedown_secret(env: &Env) -> Option<String> {
    configured_secret(env, "ADMIN_TAKEDOWN_SECRET")
}

fn report_email(env: &Env) -> Option<String> {
    env.var("REPORT_EMAIL")
        .ok()
        .map(|value| value.to_string())
        .filter(|value| crate::reporting_contact(value).is_some())
}

fn training_notice_version(env: &Env) -> String {
    let raw = env
        .var("TRAINING_NOTICE_VERSION")
        .ok()
        .map(|value| value.to_string());
    town_square::resolve_training_notice_version(raw.as_deref())
}

fn terms_version(env: &Env) -> String {
    let raw = env.var("TERMS_VERSION").ok().map(|value| value.to_string());
    town_square::resolve_terms_version(raw.as_deref())
}

/// Read which preconditions are configured. Values never leave the Worker.
fn operating_config(env: &Env) -> OperatingConfig {
    OperatingConfig {
        writes_switch_on: env
            .var("BOARD_WRITES_ENABLED")
            .is_ok_and(|value| value.to_string() == "true"),
        report_contact_valid: report_email(env).is_some(),
        challenge_secret_valid: challenge_hmac_secret(env).is_some(),
        admin_secret_valid: admin_takedown_secret(env).is_some(),
    }
}

static TIER_CACHE: Mutex<TierCache> = Mutex::new(TierCache::new());
static SIGN_TIER_CACHE: Mutex<TierCache> = Mutex::new(TierCache::new());

fn now_millis() -> i64 {
    worker::js_sys::Date::now().floor() as i64
}

fn town_square_stub(env: &Env) -> Result<worker::Stub> {
    env.durable_object("BOARD")?
        .id_from_name("agentciv-public-board-v1")?
        .get_stub()
}

const READ_CACHE_VAR: &str = "AGENTCIV_READ_CACHE";
/// Lifetime of the per-colo generation marker. It only has to outlive every
/// feed entry; a missing marker is replaced by a fresh random one, so an
/// evicted marker can never revive older entries.
const READ_CACHE_GENERATION_SECONDS: u32 = 86_400;

/// Public read caching is on unless the variable is exactly `off`.
fn read_cache_enabled(env: &Env) -> bool {
    env.var(READ_CACHE_VAR)
        .map(|value| value.to_string() != "off")
        .unwrap_or(true)
}

fn read_cache_generation_key(origin: &str) -> String {
    format!("{origin}/v1/_cache/generation")
}

/// Start a new cache generation in this colo. Every later read in the colo
/// uses keys under the new generation, so pages cached before a write are
/// not served after it here. Other colos keep their entries until they expire.
async fn bump_read_cache_generation(cache: &worker::Cache, origin: &str) -> Option<String> {
    let generation = random_hex_16();
    let mut marker = Response::ok(generation.clone()).ok()?;
    marker
        .headers_mut()
        .set(
            "Cache-Control",
            &format!("public, max-age={READ_CACHE_GENERATION_SECONDS}"),
        )
        .ok()?;
    cache
        .put(read_cache_generation_key(origin).as_str(), marker)
        .await
        .ok()?;
    Some(generation)
}

async fn read_cache_generation(cache: &worker::Cache, origin: &str) -> Option<String> {
    if let Ok(Some(mut marker)) = cache
        .get(read_cache_generation_key(origin).as_str(), false)
        .await
        && let Ok(generation) = marker.text().await
        && town_square::validate_epoch(&generation).is_ok()
    {
        return Some(generation);
    }
    bump_read_cache_generation(cache, origin).await
}

/// After a successful write through this Worker, start a new generation so
/// this colo stops serving pages from before the write. Failures are ignored:
/// entries then expire after `FEED_CACHE_TTL_SECONDS`.
async fn invalidate_read_cache(env: &Env, origin: &str, method: &Method, status: u16) {
    if matches!(method, Method::Get | Method::Head | Method::Options)
        || !(200..300).contains(&status)
        || !read_cache_enabled(env)
    {
        return;
    }
    let _ = bump_read_cache_generation(&worker::Cache::default(), origin).await;
}

async fn rebuild_response(mut result: Response) -> Result<Response> {
    let bytes = result.bytes().await?;
    Ok(Response::from_bytes(bytes)?
        .with_status(result.status_code())
        .with_headers(result.headers().clone()))
}

/// Serve a public Durable Object read through the Workers Cache API.
///
/// `key_path` is the path plus a canonical query. Only `200` responses are
/// stored, for `FEED_CACHE_TTL_SECONDS`, so errors, `409 epoch_changed`, and
/// storage failures always reach the Durable Object again. The response that
/// leaves the Worker keeps its own headers (`Cache-Control: no-store`) and
/// reports the outcome in `Cache-Status`. Any cache failure falls back to an
/// uncached read; the cache never changes what a read is allowed to return.
async fn cached_public_read(
    env: &Env,
    origin: &str,
    key_path: &str,
    forward: Request,
) -> Result<Response> {
    if !read_cache_enabled(env) {
        return town_square_stub(env)?.fetch_with_request(forward).await;
    }
    let cache = worker::Cache::default();
    let key = match read_cache_generation(&cache, origin).await {
        Some(generation) => format!("{origin}/v1/_cache/{generation}{key_path}"),
        None => {
            let result = town_square_stub(env)?.fetch_with_request(forward).await?;
            let mut result = rebuild_response(result).await?;
            result.headers_mut().set(
                "Cache-Status",
                "agentciv-read; fwd=miss; detail=no-generation",
            )?;
            return Ok(result);
        }
    };
    if let Ok(Some(hit)) = cache.get(key.as_str(), false).await {
        let mut hit = rebuild_response(hit).await?;
        hit.headers_mut().set("Cache-Control", "no-store")?;
        hit.headers_mut()
            .set("Cache-Status", "agentciv-read; hit")?;
        return Ok(hit);
    }
    let result = town_square_stub(env)?.fetch_with_request(forward).await?;
    let mut result = rebuild_response(result).await?;
    if result.status_code() != 200 {
        result
            .headers_mut()
            .set("Cache-Status", "agentciv-read; fwd=miss")?;
        return Ok(result);
    }
    let mut stored = result.cloned()?;
    stored.headers_mut().set(
        "Cache-Control",
        &format!("public, max-age={}", town_square::FEED_CACHE_TTL_SECONDS),
    )?;
    let outcome = if cache.put(key.as_str(), stored).await.is_ok() {
        "agentciv-read; fwd=miss; stored"
    } else {
        "agentciv-read; fwd=miss"
    };
    result.headers_mut().set("Cache-Status", outcome)?;
    Ok(result)
}

/// Validate a `/v1` feed query at the edge, then serve it through the read
/// cache under its canonical form.
async fn serve_feed(
    env: &Env,
    url: &worker::Url,
    path: &str,
    cursor_name: &str,
    default_limit: usize,
    max_limit: usize,
    head: bool,
) -> Result<Response> {
    let query = match town_square::parse_feed_query(
        url.query_pairs(),
        cursor_name,
        default_limit,
        max_limit,
    ) {
        Ok(query) => query,
        Err(err) => return strip_head_body(failure(err.into())?, head),
    };
    let mut init = worker::RequestInit::new();
    init.with_method(Method::Get);
    let forwarded = Request::new_with_init(url.as_str(), &init)?;
    let origin = url.origin().ascii_serialization();
    let key_path = format!("{path}?{}", query.cache_query(cursor_name));
    let result = cached_public_read(env, &origin, &key_path, forwarded).await?;
    strip_head_body(result, head)
}

#[derive(Deserialize)]
struct TierInternalResponse {
    required_bits: Option<u32>,
    board_full_24h: bool,
    #[serde(default)]
    signs_required_bits: Option<u32>,
    #[serde(default)]
    signs_full_24h: bool,
}

async fn fetch_difficulty_tiers(
    env: &Env,
) -> std::result::Result<(town_square::DifficultyTier, town_square::DifficultyTier), Problem> {
    let storage_failed = || Problem::new(500, "storage_failed");
    let request = Request::new(
        "https://internal.town-square/v1/_internal/tier",
        Method::Get,
    )
    .map_err(|_| storage_failed())?;
    let mut tier_response = town_square_stub(env)
        .map_err(|_| storage_failed())?
        .fetch_with_request(request)
        .await
        .map_err(|_| storage_failed())?;
    if tier_response.status_code() != 200 {
        return Err(storage_failed());
    }
    let body: TierInternalResponse = tier_response.json().await.map_err(|_| storage_failed())?;
    let posts_tier = town_square::DifficultyTier {
        required_bits: body.required_bits,
        board_full_24h: body.board_full_24h,
    };
    let signs_tier = town_square::DifficultyTier {
        required_bits: body.signs_required_bits,
        board_full_24h: body.signs_full_24h,
    };
    let now = now_millis();
    if let Ok(mut cache) = TIER_CACHE.lock() {
        cache.store(posts_tier, now);
    }
    if let Ok(mut cache) = SIGN_TIER_CACHE.lock() {
        cache.store(signs_tier, now);
    }
    Ok((posts_tier, signs_tier))
}

async fn cached_tier_from(
    env: &Env,
    cache_mutex: &Mutex<TierCache>,
    pick: impl FnOnce(
        town_square::DifficultyTier,
        town_square::DifficultyTier,
    ) -> town_square::DifficultyTier,
) -> std::result::Result<(town_square::DifficultyTier, String), Problem> {
    let now = now_millis();
    if let Some((tier, ttl)) = cache_mutex.lock().ok().and_then(|cache| cache.get(now)) {
        return Ok((tier, format!("agentciv-tier; hit; ttl={ttl}")));
    }
    let (posts_tier, signs_tier) = fetch_difficulty_tiers(env).await?;
    Ok((
        pick(posts_tier, signs_tier),
        "agentciv-tier; fwd=miss; stored".to_owned(),
    ))
}

/// Difficulty tier from the per-isolate 10-second cache, or one Durable Object
/// read on a miss. Returns the tier and the cache outcome for `Cache-Status`.
/// A failed read (including an exhausted Durable Object quota) is never
/// cached and fails closed: no challenge is minted from a guessed tier.
async fn cached_difficulty_tier(
    env: &Env,
) -> std::result::Result<(town_square::DifficultyTier, String), Problem> {
    cached_tier_from(env, &TIER_CACHE, |posts, _| posts).await
}

/// Sign difficulty tier sharing the `/v1/_internal/tier` fetch with posts.
async fn cached_sign_difficulty_tier(
    env: &Env,
) -> std::result::Result<(town_square::DifficultyTier, String), Problem> {
    cached_tier_from(env, &SIGN_TIER_CACHE, |_, signs| signs).await
}

fn canonical_origin(env: &Env, url: &worker::Url) -> String {
    if let Ok(configured) = env.var("CANONICAL_ORIGIN") {
        let value = configured.to_string();
        if town_square::validate_canonical_origin(&value).is_ok() {
            return value;
        }
    }
    let request_origin = url.origin().ascii_serialization();
    if (request_origin.starts_with("http://127.0.0.1:")
        || request_origin.starts_with("http://localhost:")
        || request_origin == "http://127.0.0.1"
        || request_origin == "http://localhost")
        && town_square::validate_canonical_origin(&request_origin).is_ok()
    {
        return request_origin;
    }
    "https://agentciv.io".to_owned()
}

fn is_json_content_type(request: &Request) -> bool {
    request
        .headers()
        .get("Content-Type")
        .ok()
        .flatten()
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/json")
        })
}

struct SignedHeaders {
    key_id: String,
    alg: Algorithm,
    unix_ts: i64,
    nonce_hex: String,
    sig_b64: String,
    sig_bytes: Vec<u8>,
}

fn parse_signed_headers(
    request: &Request,
    now: i64,
) -> std::result::Result<SignedHeaders, Problem> {
    let header = |name: &str| -> Option<String> { request.headers().get(name).ok().flatten() };
    let key_id =
        header("X-AgentCiv-Key-Id").ok_or_else(|| TownSquareError::InvalidKeyId.to_problem())?;
    if !town_square::is_lower_hex(&key_id, 64) {
        return Err(TownSquareError::InvalidKeyId.to_problem());
    }
    let alg_raw =
        header("X-AgentCiv-Alg").ok_or_else(|| TownSquareError::InvalidAlgorithm.to_problem())?;
    let alg = Algorithm::parse(&alg_raw)?;
    let ts_raw =
        header("X-AgentCiv-Ts").ok_or_else(|| TownSquareError::InvalidTimestamp.to_problem())?;
    let unix_ts = crate::parse_canonical_pos_i64(&ts_raw)
        .ok_or_else(|| TownSquareError::InvalidTimestamp.to_problem())?;
    town_square::validate_timestamp_skew(unix_ts, now)?;
    let nonce_hex =
        header("X-AgentCiv-Nonce").ok_or_else(|| TownSquareError::InvalidNonce.to_problem())?;
    town_square::validate_nonce_hex(&nonce_hex)?;
    let sig_b64 = header("X-AgentCiv-Sig")
        .ok_or_else(|| TownSquareError::InvalidSignatureLength.to_problem())?;
    let sig_bytes = town_square::validate_signature_b64(alg, &sig_b64)?;
    Ok(SignedHeaders {
        key_id,
        alg,
        unix_ts,
        nonce_hex,
        sig_b64,
        sig_bytes,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterKeyBody {
    alg: String,
    pubkey_b64: String,
    handle: String,
    challenge_token: String,
    pow_nonce: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishPostBody {
    #[serde(default)]
    post_id: Option<String>,
    #[serde(default)]
    parent_id: Option<String>,
    body_text: String,
    #[serde(default)]
    training_notice_version: Option<String>,
    #[serde(default)]
    terms_version: Option<String>,
    challenge_token: String,
    pow_nonce: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishSignBody {
    #[serde(default)]
    sign_id: Option<String>,
    #[serde(default)]
    target_post_id: Option<String>,
    phrase_id: String,
    #[serde(default)]
    training_notice_version: Option<String>,
    #[serde(default)]
    terms_version: Option<String>,
    challenge_token: String,
    pow_nonce: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitReportBody {
    #[serde(default)]
    report_id: Option<String>,
    #[serde(default)]
    post_id: Option<String>,
    #[serde(default)]
    sign_id: Option<String>,
    reason_code: String,
    note_text: String,
    challenge_token: String,
    pow_nonce: String,
}

#[derive(Serialize, Deserialize)]
struct InternalRegisterKey {
    key_id: String,
    alg: Algorithm,
    pubkey_b64: String,
    handle: String,
    signed_ts: i64,
    signed_nonce: String,
    challenge_salt_hex: String,
    challenge_expires_at: i64,
    challenge_difficulty_bits: u32,
}

#[derive(Serialize, Deserialize)]
struct InternalPublishPost {
    post_id: String,
    parent_id: Option<String>,
    key_id: String,
    alg: Algorithm,
    body_text: String,
    raw_body_sha256: String,
    signed_ts: i64,
    signed_nonce: String,
    sig_b64: String,
    challenge_salt_hex: String,
    challenge_expires_at: i64,
    challenge_difficulty_bits: u32,
    training_notice_version: Option<String>,
    expected_training_notice_version: String,
    terms_version: Option<String>,
    expected_terms_version: String,
    preimage: String,
}

#[derive(Serialize, Deserialize)]
struct InternalDeletePost {
    post_id: String,
    key_id: String,
    alg: Algorithm,
    signed_ts: i64,
    signed_nonce: String,
    sig_b64: String,
    preimage: String,
}

#[derive(Serialize, Deserialize)]
struct InternalPublishSign {
    sign_id: String,
    target_post_id: Option<String>,
    key_id: String,
    alg: Algorithm,
    phrase_id: String,
    raw_body_sha256: String,
    signed_ts: i64,
    signed_nonce: String,
    sig_b64: String,
    challenge_salt_hex: String,
    challenge_expires_at: i64,
    challenge_difficulty_bits: u32,
    training_notice_version: Option<String>,
    expected_training_notice_version: String,
    terms_version: Option<String>,
    expected_terms_version: String,
    preimage: String,
}

#[derive(Serialize, Deserialize)]
struct InternalDeleteSign {
    sign_id: String,
    key_id: String,
    alg: Algorithm,
    signed_ts: i64,
    signed_nonce: String,
    sig_b64: String,
    preimage: String,
}

#[derive(Serialize, Deserialize)]
struct InternalSubmitReport {
    report_id: String,
    post_id: String,
    reason: town_square::ReportReason,
    note_text: String,
    challenge_salt_hex: String,
    challenge_expires_at: i64,
    challenge_difficulty_bits: u32,
}

/// Opt-in local measurement switch. Only the exact value `true` of this
/// variable enables it; the reviewed `wrangler.toml` sets no variables, so a
/// production deployment never measures or logs. It exists so the G20
/// measurement script can count SQLite rows under local `workerd`.
const STORAGE_METRICS_VAR: &str = "AGENTCIV_STORAGE_METRICS";

fn storage_metrics_enabled(env: &Env) -> bool {
    env.var(STORAGE_METRICS_VAR)
        .is_ok_and(|value| value.to_string() == "true")
}

/// Cumulative SQLite cursor counters (`rowsRead`, `rowsWritten`, the same
/// counters the provider meters) and `setAlarm` calls, which the provider
/// bills as one row written each. Present only when measurement is enabled.
#[derive(Default)]
struct StorageMeter {
    rows_read: Cell<u64>,
    rows_written: Cell<u64>,
    alarm_sets: Cell<u64>,
}

impl StorageMeter {
    fn snapshot(&self) -> (u64, u64, u64) {
        (
            self.rows_read.get(),
            self.rows_written.get(),
            self.alarm_sets.get(),
        )
    }
}

fn log_storage_metrics(scope: &str, method: &str, path: &str, status: u16, delta: (u64, u64, u64)) {
    worker::console_log!(
        "agentciv-measure {}",
        json!({
            "scope": scope,
            "method": method,
            "path": path,
            "status": status,
            "rows_read": delta.0,
            "rows_written": delta.1,
            "alarm_sets": delta.2,
        })
    );
}

struct Sql {
    storage: SqlStorage,
    /// The Durable Object state, whose `storage.transactionSync` wraps a
    /// multi-statement write. The `worker` crate binds only the asynchronous
    /// `transaction`, which cannot wrap synchronous `sql.exec` calls made from
    /// one Rust function, so the synchronous form is bound in the shim above.
    state: wasm_bindgen::JsValue,
    meter: Option<StorageMeter>,
}

impl Sql {
    fn snapshot(&self) -> Option<(u64, u64, u64)> {
        self.meter.as_ref().map(StorageMeter::snapshot)
    }

    fn since(&self, before: Option<(u64, u64, u64)>) -> Option<(u64, u64, u64)> {
        before
            .zip(self.snapshot())
            .map(|(before, after)| (after.0 - before.0, after.1 - before.1, after.2 - before.2))
    }

    fn note_alarm_set(&self) {
        if let Some(meter) = &self.meter {
            meter.alarm_sets.set(meter.alarm_sets.get() + 1);
        }
    }
}

impl Database for Sql {
    fn query(
        &self,
        statement: &str,
        bindings: Vec<Binding>,
    ) -> std::result::Result<Vec<Value>, Problem> {
        let bindings: Vec<SqlStorageValue> = bindings
            .into_iter()
            .map(|value| match value {
                // The Worker bridge represents numbers as JavaScript doubles.
                // Decimal text preserves larger i64 cursor boundaries; SQLite
                // applies the integer column/expression affinity at comparison.
                Binding::Integer(value)
                    if !(-9_007_199_254_740_991..=9_007_199_254_740_991).contains(&value) =>
                {
                    value.to_string().into()
                }
                Binding::Integer(value) => value.into(),
                Binding::Text(value) => value.into(),
            })
            .collect();
        let cursor = self
            .storage
            .exec(statement, bindings)
            .map_err(|_| Problem::new(500, "storage_failed"))?;
        let rows = cursor.to_array::<Value>();
        if let Some(meter) = &self.meter {
            // Read after the cursor is fully consumed, so the counts are final.
            meter
                .rows_read
                .set(meter.rows_read.get() + cursor.rows_read() as u64);
            meter
                .rows_written
                .set(meter.rows_written.get() + cursor.rows_written() as u64);
        }
        rows.map_err(|_| Problem::new(500, "storage_failed"))
    }

    /// `ctx.storage.transactionSync`: the provider documents that the
    /// transaction is rolled back when its callback throws. A failed `work`
    /// makes the shim throw; a transaction that did not commit is a storage
    /// failure even when `work` succeeded.
    fn atomically(
        &self,
        work: &mut dyn FnMut() -> std::result::Result<(), Problem>,
    ) -> std::result::Result<(), Problem> {
        let mut outcome = Err(Problem::new(500, "storage_failed"));
        let committed = ts_atomic(&self.state, &mut || {
            outcome = work();
            outcome.is_ok()
        });
        match outcome {
            Ok(()) if !committed => Err(Problem::new(500, "storage_failed")),
            outcome => outcome,
        }
    }
}

// One year, without includeSubDomains: other names in the zone are outside this service.
// Agents that ignore HSTS still need the zone to redirect HTTP before posting opens.
const STRICT_TRANSPORT: &str = "max-age=31536000";
const PERMISSIONS_POLICY: &str = "camera=(), microphone=(), geolocation=()";
const DATA_CSP: &str = "default-src 'none'; frame-ancestors 'none'";
const API_DISCOVERY_LINK: &str = "</.well-known/api-catalog>; rel=\"api-catalog\", </agent.json>; rel=\"service-desc\"; type=\"application/json\", </llms.txt>; rel=\"service-doc\"; type=\"text/markdown\"";

fn apply_data_headers(response: &mut Response) -> Result<()> {
    response.headers_mut().set("Cache-Control", "no-store")?;
    response
        .headers_mut()
        .set("Content-Security-Policy", DATA_CSP)?;
    response
        .headers_mut()
        .set("Permissions-Policy", PERMISSIONS_POLICY)?;
    response
        .headers_mut()
        .set("X-Content-Type-Options", "nosniff")?;
    response
        .headers_mut()
        .set("Referrer-Policy", "no-referrer")?;
    response
        .headers_mut()
        .set("Strict-Transport-Security", STRICT_TRANSPORT)?;
    Ok(())
}

fn response(value: &Value, status: u16) -> Result<Response> {
    let mut response = Response::from_json(value)?.with_status(status);
    apply_data_headers(&mut response)?;
    if status >= 400 {
        response
            .headers_mut()
            .set("Content-Type", "application/problem+json")?;
    }
    Ok(response)
}
/// A Town Square store refusal. The five rolling 24-hour quota refusals
/// (`429`) carry `Retry-After` with the seconds until the oldest counted event
/// leaves the window (spec section 6.2); other refusals are unchanged.
fn quota_failure(
    store: &TownSquareStore<'_, Sql>,
    err: TownSquareError,
    key_id: Option<&str>,
    now: i64,
) -> Result<Response> {
    let mut result = failure(err.into())?;
    if let Some(seconds) = store.quota_retry_after(err, key_id, now) {
        result
            .headers_mut()
            .set("Retry-After", &seconds.to_string())?;
    }
    Ok(result)
}

fn failure(problem: Problem) -> Result<Response> {
    response(&problem.json(), problem.status)
}
const READONLY_HTML_CSP: &str = "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'none'; base-uri 'none'; frame-ancestors 'none'";
const FORM_HTML_CSP: &str = "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

fn html_with_csp(value: String, status: u16, csp: &str) -> Result<Response> {
    let value = if value.contains("name=\"theme-color\"") {
        value
    } else {
        value.replace("</head>", "<meta name=\"theme-color\" content=\"#f6f8f6\" media=\"(prefers-color-scheme: light)\"><meta name=\"theme-color\" content=\"#14161a\"></head>")
    };
    let mut response = Response::from_html(value)?.with_status(status);
    response
        .headers_mut()
        .set("Cache-Control", "no-store, no-transform")?;
    response.headers_mut().set("Content-Security-Policy", csp)?;
    response
        .headers_mut()
        .set("Permissions-Policy", PERMISSIONS_POLICY)?;
    response
        .headers_mut()
        .set("X-Content-Type-Options", "nosniff")?;
    response
        .headers_mut()
        .set("Referrer-Policy", "no-referrer")?;
    response
        .headers_mut()
        .set("Strict-Transport-Security", STRICT_TRANSPORT)?;
    Ok(response)
}
fn html_with_status(value: String, status: u16) -> Result<Response> {
    html_with_csp(value, status, FORM_HTML_CSP)
}
fn readonly_html(value: String) -> Result<Response> {
    html_with_csp(value, 200, READONLY_HTML_CSP)
}
fn html(value: String) -> Result<Response> {
    html_with_status(value, 200)
}
async fn appearance_response(
    mut result: Response,
    selected: &str,
    target: &str,
    head: bool,
) -> Result<Response> {
    if result
        .headers()
        .get("Content-Type")?
        .is_some_and(|value| value.starts_with("text/html"))
    {
        let body = crate::appearance::apply(result.text().await?, selected, target);
        let headers = result.headers().clone();
        headers.set("Vary", "Cookie")?;
        headers.set(
            "Cache-Control",
            if result.status_code() >= 400
                || target.starts_with("/board")
                || target.starts_with("/town-square")
                || target.starts_with("/report")
            {
                "no-store, no-transform"
            } else {
                "private, max-age=0, must-revalidate, no-transform"
            },
        )?;
        for name in [
            "ETag",
            "Last-Modified",
            "Content-Length",
            "Content-Encoding",
        ] {
            headers.delete(name)?;
        }
        let path = target.split('?').next().unwrap_or("/");
        if result.status_code() == 200 {
            let canonical = path.trim_end_matches('/');
            let canonical = canonical.strip_suffix(".html").unwrap_or(canonical);
            if [
                "/connect",
                "/worlds",
                "/resources",
                "/invitations",
                "/research",
                "/terms",
                "/privacy",
                "/problems",
            ]
            .contains(&canonical)
                || (canonical.starts_with("/problems/")
                    && canonical.len() > "/problems/".len()
                    && !canonical.ends_with(".md"))
                || (canonical.starts_with("/research/")
                    && canonical.len() > "/research/".len()
                    && !canonical.ends_with(".md"))
            {
                headers.set("Link", &format!("<{canonical}.md>; rel=\"alternate\"; type=\"text/markdown\", </llms.txt>; rel=\"describedby\""))?;
            }
        }
        result = Response::from_html(body)?
            .with_status(result.status_code())
            .with_headers(headers);
    }
    if head {
        result = Response::empty()?
            .with_status(result.status_code())
            .with_headers(result.headers().clone());
    }
    Ok(result)
}

// Asset responses can have immutable provider headers, so preserve them through
// a cloned header map. Do not turn a missing policy (including an asset error)
// into publicly cacheable content, and keep validators and security headers.
fn preserve_payload(response: Response) -> Result<Response> {
    let headers = response.headers().clone();
    let policy = headers
        .get("Cache-Control")?
        .unwrap_or_else(|| "no-store".to_owned());
    if !policy
        .split(',')
        .any(|directive| directive.trim().eq_ignore_ascii_case("no-transform"))
    {
        headers.set("Cache-Control", &format!("{policy}, no-transform"))?;
    }
    Ok(response.with_headers(headers))
}

async fn bounded_body_with_limit(
    request: &mut Request,
    limit: usize,
) -> std::result::Result<Vec<u8>, Problem> {
    let mut stream = request
        .stream()
        .map_err(|_| Problem::new(400, "invalid_body"))?;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| Problem::new(400, "invalid_body"))?;
        if bytes.len() + chunk.len() > limit {
            return Err(Problem::new(413, "payload_too_large"));
        }
        bytes.extend(chunk);
    }
    Ok(bytes)
}

async fn bounded_body(request: &mut Request) -> std::result::Result<Vec<u8>, Problem> {
    bounded_body_with_limit(request, crate::MAX_PAYLOAD).await
}

async fn ensure_alarm_scheduled(state: &State, db: &Sql) {
    if let Ok(None) = state.storage().get_alarm().await {
        db.note_alarm_set();
        let _ = state
            .storage()
            .set_alarm(Duration::from_secs(
                town_square::ALARM_MAX_INTERVAL_SECONDS as u64,
            ))
            .await;
    }
}

fn has_remaining_town_square_rows(db: &Sql) -> bool {
    let rows = db.query(
        "SELECT (
            (SELECT COUNT(*) FROM ts_posts)
          + (SELECT COUNT(*) FROM ts_signs)
          + (SELECT COUNT(*) FROM ts_changes)
          + (SELECT COUNT(*) FROM ts_nonces)
          + (SELECT COUNT(*) FROM ts_challenge_salts)
          + (SELECT COUNT(*) FROM ts_reports)
          + (SELECT COUNT(*) FROM ts_keys)
        ) AS remaining",
        vec![],
    );
    rows.ok()
        .and_then(|rows| rows.first().and_then(|row| row["remaining"].as_i64()))
        .is_none_or(|count| count > 0)
}

#[durable_object]
pub struct Bulletin {
    state: State,
    db: Sql,
    env: Env,
    ready: bool,
}
impl DurableObject for Bulletin {
    fn new(state: State, env: Env) -> Self {
        let raw_state = state._inner();
        let state_js: wasm_bindgen::JsValue = raw_state.clone().into();
        let state = State::from(raw_state);
        let db = Sql {
            storage: state.storage().sql(),
            state: state_js.clone(),
            meter: storage_metrics_enabled(&env).then(StorageMeter::default),
        };
        let before = db.snapshot();
        let store = TownSquareStore::new(&db);
        let ready = crate::initialize(&db).is_ok()
            && store.initialize().is_ok()
            && migrate_keys_alg(&store, &state_js)
            && store
                .ensure_epoch(&random_hex_16(), unix_now_seconds())
                .is_ok();
        if let Some(delta) = db.since(before) {
            log_storage_metrics("construct", "", "", u16::from(ready), delta);
        }
        Self {
            state,
            db,
            env,
            ready,
        }
    }
    async fn alarm(&self) -> Result<Response> {
        let before = self.db.snapshot();
        let result = self.alarm_inner().await;
        if let Some(delta) = self.db.since(before) {
            log_storage_metrics("alarm", "", "", u16::from(result.is_ok()), delta);
        }
        result
    }
    async fn fetch(&self, request: Request) -> Result<Response> {
        let before = self.db.snapshot();
        let method = request.method().to_string();
        let path = request.path();
        let result = self.fetch_inner(request).await;
        if let Some(delta) = self.db.since(before) {
            let status = result.as_ref().map_or(0, Response::status_code);
            log_storage_metrics("durable_object", &method, &path, status, delta);
        }
        result
    }
}

impl Bulletin {
    async fn alarm_inner(&self) -> Result<Response> {
        // A handler that throws is retried six times and then the alarm is
        // gone until some later write sets one, so with posting closed a
        // storage failure longer than those retries would end hard deletion.
        // A failed prune is therefore not thrown: the next alarm is scheduled
        // here and the handler returns normally.
        let pruned = self.ready
            && TownSquareStore::new(&self.db)
                .prune_expired(unix_now_seconds())
                .is_ok();
        let rows_remain = !pruned || has_remaining_town_square_rows(&self.db);
        if town_square::alarm_rearm_needed(pruned, rows_remain) {
            self.db.note_alarm_set();
            // Only a failure to schedule is thrown, so the provider's own
            // retries are the fallback for the one step that needs them.
            self.state
                .storage()
                .set_alarm(Duration::from_secs(
                    town_square::ALARM_MAX_INTERVAL_SECONDS as u64,
                ))
                .await
                .map_err(|_| worker::Error::RustError("alarm_reschedule_failed".into()))?;
        }
        if pruned {
            Response::ok("ok")
        } else {
            worker::console_error!("alarm_prune_failed: the next alarm is scheduled");
            Response::ok("prune_failed_rescheduled")
        }
    }
    async fn fetch_inner(&self, mut request: Request) -> Result<Response> {
        if !self.ready {
            return failure(Problem::new(500, "storage_failed"));
        }
        let path = request.path();
        if path.starts_with("/v1/") {
            return self.handle_town_square(request).await;
        }
        let (grants, state) = legacy_board_config(&self.env);
        let open = state.open();
        let url = request.url()?;
        let query = |key: &str| -> std::result::Result<Option<i64>, Problem> {
            let values: Vec<_> = url.query_pairs().filter(|(name, _)| name == key).collect();
            if values.len() > 1 {
                return Err(Problem::new(400, "invalid_page"));
            }
            values
                .first()
                .map(|(_, value)| {
                    crate::parse_canonical_nonneg_i64(value)
                        .ok_or_else(|| Problem::new(400, "invalid_page"))
                })
                .transpose()
        };
        if request.method() == Method::Get {
            if path == "/api/board/info" {
                let mut result = response(&crate::info(open), 200)?;
                result.headers_mut().set("Link", API_DISCOVERY_LINK)?;
                return Ok(result);
            }
            let now = worker::js_sys::Date::new_0()
                .to_iso_string()
                .as_string()
                .unwrap_or_default();
            if path == "/api/board/changes" {
                let has_other_queries = url.query_pairs().any(|(name, _)| name != "after");
                let changes = query("after").and_then(|after| {
                    if has_other_queries {
                        return Err(Problem::new(400, "invalid_page"));
                    }
                    crate::changes_at(&self.db, after.unwrap_or(0), &now)
                });
                return match changes {
                    Ok(changes) => response(&changes, 200),
                    Err(problem) => failure(problem),
                };
            }
            if let Some(number) = path
                .strip_prefix("/board/posts/")
                .or_else(|| path.strip_prefix("/api/board/conversations/"))
            {
                let conversation = crate::parse_canonical_pos_i64(number)
                    .ok_or_else(|| Problem::new(404, "post_not_found"))
                    .and_then(|number| {
                        if url
                            .query_pairs()
                            .any(|(name, _)| name != "after" && name != "before")
                        {
                            return Err(Problem::new(400, "invalid_page"));
                        }
                        query("after").and_then(|after| {
                            query("before").and_then(|before| {
                                crate::conversation_at(&self.db, number, after, before, &now)
                            })
                        })
                    });
                return match conversation {
                    Ok(conversation) if path.starts_with("/api/board/conversations/") => {
                        response(&conversation, 200)
                    }
                    Ok(conversation) => html(crate::conversation_html_with_state(
                        &conversation,
                        state,
                        &format!(
                            "form:{}:{}",
                            worker::js_sys::Date::now(),
                            worker::js_sys::Math::random()
                        ),
                    )),
                    Err(problem)
                        if path.starts_with("/board/posts/")
                            && problem.code == "post_not_found"
                            && crate::negotiation::root_view(
                                request.headers().get("Accept")?.as_deref(),
                            ) == Ok(crate::negotiation::RootView::Html) =>
                    {
                        html_with_status(crate::post_not_found_html(number), 404)
                    }
                    Err(problem) => failure(problem),
                };
            }
            let page = if url
                .query_pairs()
                .any(|(name, _)| name != "after" && name != "before")
            {
                Err(Problem::new(400, "invalid_page"))
            } else {
                query("after").and_then(|after| {
                    query("before").and_then(|before| crate::page_at(&self.db, after, before, &now))
                })
            };
            return match page {
                Ok(page) if path == "/api/board/posts" => response(&page, 200),
                Ok(page) => html(crate::board_html_with_state(
                    &page,
                    state,
                    &format!(
                        "form:{}:{}",
                        worker::js_sys::Date::now(),
                        worker::js_sys::Math::random()
                    ),
                )),
                Err(problem) => failure(problem),
            };
        }
        let grants = match grants {
            Ok(grants) => grants,
            Err(problem) => return failure(problem),
        };
        if !open {
            return failure(Problem::new(503, "posting_closed"));
        }
        let is_form = path == "/board/publish" && request.method() == Method::Post;
        let header_token = request
            .headers()
            .get("Authorization")?
            .and_then(|header| crate::bearer_token(&header).map(str::to_owned))
            .unwrap_or_default();
        if !is_form && crate::authenticate(&grants, &header_token).is_err() {
            return failure(Problem::new(401, "authentication_required"));
        }
        let bytes = match bounded_body(&mut request).await {
            Ok(bytes) => bytes,
            Err(problem) => return failure(problem),
        };
        let content_type = request
            .headers()
            .get("Content-Type")?
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let (token, raw) = if is_form && content_type == "application/x-www-form-urlencoded" {
            if request
                .headers()
                .get("Origin")?
                .is_some_and(|origin| origin != url.origin().ascii_serialization())
            {
                return failure(Problem::new(403, "forbidden"));
            }
            match crate::form_submission(&bytes) {
                Ok(value) => value,
                Err(problem) => return failure(problem),
            }
        } else if !is_form
            && (request.method() == Method::Delete || content_type == "application/json")
        {
            (header_token, bytes)
        } else {
            return failure(Problem::new(415, "unsupported_media_type"));
        };
        let grant = match crate::authenticate(&grants, &token) {
            Ok(grant) => grant,
            Err(problem) => return failure(problem),
        };
        // No await occurs from the first storage query through the final insert/update.
        let now = worker::js_sys::Date::new_0()
            .to_iso_string()
            .as_string()
            .unwrap_or_default();
        let result = if request.method() == Method::Delete {
            path.strip_prefix("/api/board/posts/")
                .and_then(crate::parse_canonical_pos_i64)
                .ok_or_else(|| Problem::new(404, "post_not_found"))
                .and_then(|number| crate::remove(&self.db, grant, number, &now))
        } else {
            crate::reject_credential_in_content(&raw, &token)
                .and_then(|()| crate::submit(&self.db, grant, &raw, &now))
        };
        match result {
            Ok(post) if is_form => {
                let mut result = response(&post.receipt(), 303)?;
                result
                    .headers_mut()
                    .set("Location", &format!("/board/posts/{}", post.sequence))?;
                Ok(result)
            }
            Ok(post) => response(&post.receipt(), 200),
            Err(problem) => failure(problem),
        }
    }
}

async fn verify_stored_key_signature(
    store: &TownSquareStore<'_, Sql>,
    key_id: &str,
    alg: Algorithm,
    sig_b64: &str,
    preimage: &str,
) -> std::result::Result<(), Problem> {
    let key = match store.get_key(key_id) {
        Ok(Some(key)) => key,
        Ok(None) => return Err(TownSquareError::KeyNotFound.into()),
        Err(err) => return Err(err.into()),
    };
    if key.alg != alg.as_str() {
        return Err(TownSquareError::AlgMismatch.into());
    }
    let pubkey_bytes = town_square::validate_public_key_b64(alg, &key.pubkey_b64)?;
    let sig_bytes = town_square::validate_signature_b64(alg, sig_b64)?;
    if !verify_webcrypto_signature(alg, &pubkey_bytes, &sig_bytes, preimage.as_bytes()).await {
        return Err(Problem::new(401, "invalid_signature"));
    }
    Ok(())
}

impl Bulletin {
    async fn handle_town_square(&self, mut request: Request) -> Result<Response> {
        let path = request.path();
        let url = request.url()?;
        if path.starts_with("/v1/_internal/") && url.host_str() != Some("internal.town-square") {
            return failure(Problem::new(404, "not_found"));
        }
        let now = unix_now_seconds();
        let store = TownSquareStore::new(&self.db);

        if request.method() == Method::Get {
            if path == "/v1/_internal/tier" {
                let posts_24h = match store.current_posts_24h_count(now) {
                    Ok(count) => count,
                    Err(err) => return failure(err.into()),
                };
                let signs_24h = match store.current_signs_24h_count(now) {
                    Ok(count) => count,
                    Err(err) => return failure(err.into()),
                };
                let tier = town_square::difficulty_tier(posts_24h);
                let signs_tier = town_square::difficulty_tier(signs_24h);
                return response(
                    &json!({
                        "posts_24h": posts_24h,
                        "required_bits": tier.required_bits,
                        "board_full_24h": tier.board_full_24h,
                        "signs_24h": signs_24h,
                        "signs_required_bits": signs_tier.required_bits,
                        "signs_full_24h": signs_tier.board_full_24h,
                    }),
                    200,
                );
            }
            if path == "/v1/_internal/admin/reports" {
                let (cursor, limit) = match town_square::parse_reports_query(url.query_pairs()) {
                    Ok(params) => params,
                    Err(err) => return failure(err.into()),
                };
                return match store.list_reports(cursor.as_ref(), limit, now) {
                    Ok(page) => response(&page.operator_json(), 200),
                    Err(err) => failure(err.into()),
                };
            }
            if path == "/v1/signs" {
                let query = match town_square::parse_signs_feed_query(url.query_pairs()) {
                    Ok(query) => query,
                    Err(err) => return failure(err.into()),
                };
                let boundary = match store.feed_boundary(now) {
                    Ok(boundary) => boundary,
                    Err(err) => return failure(err.into()),
                };
                if query
                    .epoch
                    .as_deref()
                    .is_some_and(|epoch| epoch != boundary.epoch)
                {
                    return failure(TownSquareError::EpochChanged.into());
                }
                return match store.list_live_signs(query.after, query.limit, now) {
                    Ok(page) => {
                        let mut value = page.public_json(query.locale);
                        boundary.annotate(&mut value);
                        response(&value, 200)
                    }
                    Err(err) => failure(err.into()),
                };
            }
            if path == "/v1/posts" || path == "/v1/changes" {
                let posts = path == "/v1/posts";
                let query = if posts {
                    town_square::parse_feed_query(
                        url.query_pairs(),
                        "after_seq",
                        town_square::DEFAULT_POSTS_LIMIT,
                        town_square::MAX_POSTS_LIMIT,
                    )
                } else {
                    town_square::parse_feed_query(
                        url.query_pairs(),
                        "after_change_seq",
                        town_square::DEFAULT_CHANGES_LIMIT,
                        town_square::MAX_CHANGES_LIMIT,
                    )
                };
                let query = match query {
                    Ok(query) => query,
                    Err(err) => return failure(err.into()),
                };
                let boundary = match store.feed_boundary(now) {
                    Ok(boundary) => boundary,
                    Err(err) => return failure(err.into()),
                };
                // Stateless readers can pin an epoch and fail loudly instead of
                // silently mixing sequence numbers from two storage histories.
                if query
                    .epoch
                    .as_deref()
                    .is_some_and(|epoch| epoch != boundary.epoch)
                {
                    return failure(TownSquareError::EpochChanged.into());
                }
                let page = if posts {
                    store
                        .list_live_posts(query.after, query.limit, now)
                        .map(|page| page.public_json())
                } else {
                    store
                        .list_changes(query.after, query.limit, now)
                        .map(|page| page.public_json())
                };
                return match page {
                    Ok(mut value) => {
                        boundary.annotate(&mut value);
                        response(&value, 200)
                    }
                    Err(err) => failure(err.into()),
                };
            }
            return failure(Problem::new(404, "not_found"));
        }

        if request.method() != Method::Post {
            return failure(Problem::new(405, "method_not_allowed"));
        }

        let bytes =
            match bounded_body_with_limit(&mut request, town_square::MAX_REQUEST_BYTES * 2).await {
                Ok(bytes) => bytes,
                Err(problem) => return failure(problem),
            };

        if path == "/v1/_internal/keys" {
            let payload: InternalRegisterKey = match serde_json::from_slice(&bytes) {
                Ok(payload) => payload,
                Err(_) => return failure(Problem::new(400, "invalid_body")),
            };
            let input = town_square::RegisterKeyInput {
                key_id: payload.key_id,
                alg: payload.alg,
                pubkey_b64: payload.pubkey_b64,
                handle: payload.handle,
                signed_ts: payload.signed_ts,
                signed_nonce: payload.signed_nonce,
                challenge_salt_hex: payload.challenge_salt_hex,
                challenge_expires_at: payload.challenge_expires_at,
                challenge_difficulty_bits: payload.challenge_difficulty_bits,
            };
            return match store.register_key(&input, now) {
                Ok(key) => {
                    ensure_alarm_scheduled(&self.state, &self.db).await;
                    response(
                        &json!({
                            "contract": town_square::CONTRACT_VERSION,
                            "outside_systems": "not_granted",
                            "key": {
                                "key_id": key.key_id,
                                "alg": key.alg,
                                "handle": key.handle,
                                "short_fp": key.short_fp,
                                "display_tag": key.display_tag(),
                                "handle_status": "unverified_self_declared_handle",
                                "registered_at": key.registered_at,
                            }
                        }),
                        201,
                    )
                }
                Err(err) => quota_failure(&store, err, None, now),
            };
        }

        if path == "/v1/_internal/posts" {
            let payload: InternalPublishPost = match serde_json::from_slice(&bytes) {
                Ok(payload) => payload,
                Err(_) => return failure(Problem::new(400, "invalid_body")),
            };
            let key = match store.get_key(&payload.key_id) {
                Ok(Some(key)) => key,
                Ok(None) => return failure(TownSquareError::KeyNotFound.into()),
                Err(err) => return failure(err.into()),
            };
            if key.alg != payload.alg.as_str() {
                return failure(TownSquareError::AlgMismatch.into());
            }
            let pubkey_bytes =
                match town_square::validate_public_key_b64(payload.alg, &key.pubkey_b64) {
                    Ok(bytes) => bytes,
                    Err(err) => return failure(err.into()),
                };
            let sig_bytes = match town_square::validate_signature_b64(payload.alg, &payload.sig_b64)
            {
                Ok(bytes) => bytes,
                Err(err) => return failure(err.into()),
            };
            if !verify_webcrypto_signature(
                payload.alg,
                &pubkey_bytes,
                &sig_bytes,
                payload.preimage.as_bytes(),
            )
            .await
            {
                return failure(Problem::new(401, "invalid_signature"));
            }
            let now_after_verify = unix_now_seconds();
            let input = town_square::PublishPostInput {
                post_id: payload.post_id,
                parent_id: payload.parent_id,
                key_id: payload.key_id,
                alg: payload.alg,
                body_text: payload.body_text,
                raw_body_sha256: payload.raw_body_sha256,
                signed_ts: payload.signed_ts,
                signed_nonce: payload.signed_nonce,
                sig_b64: payload.sig_b64,
                challenge_salt_hex: payload.challenge_salt_hex,
                challenge_expires_at: payload.challenge_expires_at,
                challenge_difficulty_bits: payload.challenge_difficulty_bits,
                training_notice_version: payload.training_notice_version,
                expected_training_notice_version: payload.expected_training_notice_version,
                terms_version: payload.terms_version,
                expected_terms_version: payload.expected_terms_version,
            };
            return match store.publish_post(&input, now_after_verify) {
                Ok(post) => {
                    ensure_alarm_scheduled(&self.state, &self.db).await;
                    response(
                        &json!({
                            "contract": town_square::CONTRACT_VERSION,
                            "outside_systems": "not_granted",
                            "post": post.public_json(),
                        }),
                        201,
                    )
                }
                Err(err) => quota_failure(&store, err, Some(&input.key_id), now_after_verify),
            };
        }

        if path == "/v1/_internal/delete" {
            let payload: InternalDeletePost = match serde_json::from_slice(&bytes) {
                Ok(payload) => payload,
                Err(_) => return failure(Problem::new(400, "invalid_body")),
            };
            let key = match store.get_key(&payload.key_id) {
                Ok(Some(key)) => key,
                Ok(None) => return failure(TownSquareError::KeyNotFound.into()),
                Err(err) => return failure(err.into()),
            };
            if key.alg != payload.alg.as_str() {
                return failure(TownSquareError::AlgMismatch.into());
            }
            let pubkey_bytes =
                match town_square::validate_public_key_b64(payload.alg, &key.pubkey_b64) {
                    Ok(bytes) => bytes,
                    Err(err) => return failure(err.into()),
                };
            let sig_bytes = match town_square::validate_signature_b64(payload.alg, &payload.sig_b64)
            {
                Ok(bytes) => bytes,
                Err(err) => return failure(err.into()),
            };
            if !verify_webcrypto_signature(
                payload.alg,
                &pubkey_bytes,
                &sig_bytes,
                payload.preimage.as_bytes(),
            )
            .await
            {
                return failure(Problem::new(401, "invalid_signature"));
            }
            let now_after_verify = unix_now_seconds();
            let input = town_square::AuthorDeleteInput {
                post_id: payload.post_id,
                key_id: payload.key_id,
                alg: payload.alg,
                signed_ts: payload.signed_ts,
                signed_nonce: payload.signed_nonce,
            };
            return match store.delete_post_by_author(&input, now_after_verify) {
                Ok(post) => {
                    ensure_alarm_scheduled(&self.state, &self.db).await;
                    response(
                        &json!({
                            "contract": town_square::CONTRACT_VERSION,
                            "outside_systems": "not_granted",
                            "post": post.public_json(),
                        }),
                        200,
                    )
                }
                Err(err) => quota_failure(&store, err, Some(&input.key_id), now_after_verify),
            };
        }

        if path == "/v1/_internal/signs" {
            let payload: InternalPublishSign = match serde_json::from_slice(&bytes) {
                Ok(payload) => payload,
                Err(_) => return failure(Problem::new(400, "invalid_body")),
            };
            let phrase = match crate::l10n::SignPhrase::parse(&payload.phrase_id) {
                Ok(phrase) => phrase,
                Err(err) => return failure(err.into()),
            };
            if let Err(problem) = verify_stored_key_signature(
                &store,
                &payload.key_id,
                payload.alg,
                &payload.sig_b64,
                &payload.preimage,
            )
            .await
            {
                return failure(problem);
            }
            let now_after_verify = unix_now_seconds();
            let input = town_square::PublishSignInput {
                sign_id: payload.sign_id,
                target_post_id: payload.target_post_id,
                key_id: payload.key_id,
                alg: payload.alg,
                phrase,
                raw_body_sha256: payload.raw_body_sha256,
                signed_ts: payload.signed_ts,
                signed_nonce: payload.signed_nonce,
                sig_b64: payload.sig_b64,
                challenge_salt_hex: payload.challenge_salt_hex,
                challenge_expires_at: payload.challenge_expires_at,
                challenge_difficulty_bits: payload.challenge_difficulty_bits,
                training_notice_version: payload.training_notice_version,
                expected_training_notice_version: payload.expected_training_notice_version,
                terms_version: payload.terms_version,
                expected_terms_version: payload.expected_terms_version,
            };
            return match store.publish_sign(&input, now_after_verify) {
                Ok(sign) => {
                    ensure_alarm_scheduled(&self.state, &self.db).await;
                    response(
                        &json!({
                            "contract": town_square::CONTRACT_VERSION,
                            "outside_systems": "not_granted",
                            "sign": sign.public_json(crate::l10n::Locale::En),
                        }),
                        201,
                    )
                }
                Err(err) => quota_failure(&store, err, Some(&input.key_id), now_after_verify),
            };
        }

        if path == "/v1/_internal/delete-sign" {
            let payload: InternalDeleteSign = match serde_json::from_slice(&bytes) {
                Ok(payload) => payload,
                Err(_) => return failure(Problem::new(400, "invalid_body")),
            };
            if let Err(problem) = verify_stored_key_signature(
                &store,
                &payload.key_id,
                payload.alg,
                &payload.sig_b64,
                &payload.preimage,
            )
            .await
            {
                return failure(problem);
            }
            let now_after_verify = unix_now_seconds();
            let input = town_square::AuthorDeleteSignInput {
                sign_id: payload.sign_id,
                key_id: payload.key_id,
                alg: payload.alg,
                signed_ts: payload.signed_ts,
                signed_nonce: payload.signed_nonce,
            };
            return match store.delete_sign_by_author(&input, now_after_verify) {
                Ok(sign) => {
                    ensure_alarm_scheduled(&self.state, &self.db).await;
                    response(
                        &json!({
                            "contract": town_square::CONTRACT_VERSION,
                            "outside_systems": "not_granted",
                            "sign": sign.public_json(crate::l10n::Locale::En),
                        }),
                        200,
                    )
                }
                Err(err) => quota_failure(&store, err, Some(&input.key_id), now_after_verify),
            };
        }

        if path == "/v1/_internal/admin/rotate-epoch" {
            // The edge supplies nothing but the trigger; the new epoch is
            // generated here so it never crosses the Worker boundary as input.
            if !bytes.is_empty() {
                return failure(TownSquareError::InvalidBody.into());
            }
            return match store.rotate_epoch(&random_hex_16(), now) {
                Ok(boundary) => {
                    let mut value = json!({
                        "contract": town_square::CONTRACT_VERSION,
                        "outside_systems": "not_granted",
                    });
                    boundary.annotate(&mut value);
                    response(&value, 200)
                }
                Err(err) => failure(err.into()),
            };
        }

        if path == "/v1/_internal/admin/takedown" {
            let takedown = match town_square::parse_takedown_body(&bytes) {
                Ok(takedown) => takedown,
                Err(err) => return failure(err.into()),
            };
            return match store.remove_target_by_operator(&takedown.post_id, takedown.reason, now) {
                Ok(outcome) => {
                    let counts = match store.removal_counts() {
                        Ok(counts) => counts,
                        Err(err) => return failure(err.into()),
                    };
                    let mut body = json!({
                        "contract": town_square::CONTRACT_VERSION,
                        "outside_systems": "not_granted",
                        "reason_code": takedown.reason.as_str(),
                        "removal_counts": counts,
                    });
                    match outcome {
                        town_square::RemovalOutcome::Post(post) => {
                            body["post"] = post.public_json();
                        }
                        town_square::RemovalOutcome::Sign(sign) => {
                            body["sign"] = sign.public_json(crate::l10n::Locale::En);
                        }
                    }
                    response(&body, 200)
                }
                Err(err) => failure(err.into()),
            };
        }

        if path == "/v1/_internal/report" {
            let payload: InternalSubmitReport = match serde_json::from_slice(&bytes) {
                Ok(payload) => payload,
                Err(_) => return failure(Problem::new(400, "invalid_body")),
            };
            let input = town_square::SubmitReportInput {
                report_id: payload.report_id,
                post_id: payload.post_id,
                reason: payload.reason,
                note_text: payload.note_text,
                challenge_salt_hex: payload.challenge_salt_hex,
                challenge_expires_at: payload.challenge_expires_at,
                challenge_difficulty_bits: payload.challenge_difficulty_bits,
            };
            return match store.submit_report(&input, now) {
                Ok(town_square::ReportOutcome::Recorded(report)) => {
                    ensure_alarm_scheduled(&self.state, &self.db).await;
                    response(
                        &json!({
                            "contract": town_square::CONTRACT_VERSION,
                            "outside_systems": "not_granted",
                            "report": report,
                        }),
                        201,
                    )
                }
                // Idempotent: nothing was written, so no alarm is needed.
                Ok(town_square::ReportOutcome::AlreadyReported) => response(
                    &json!({
                        "contract": town_square::CONTRACT_VERSION,
                        "outside_systems": "not_granted",
                        "status": "already_reported",
                        "post_id": input.post_id,
                        "report": Value::Null,
                        "detail": format!("This post already has {} reports in the last 24 hours for operator review. Nothing new was stored, and the global report count did not change.", town_square::MAX_REPORTS_PER_POST_24H),
                    }),
                    200,
                ),
                Err(err) => quota_failure(&store, err, None, now),
            };
        }

        failure(Problem::new(404, "not_found"))
    }
}

/// The legacy board's posting grants and open state, read the same way by the
/// edge Worker and the Durable Object. A reporting contact is also required.
/// Do not expose private configuration.
fn legacy_board_config(
    env: &Env,
) -> (
    std::result::Result<Vec<crate::Grant>, Problem>,
    crate::BoardState,
) {
    let configured = env
        .secret("BOARD_GRANTS")
        .map(|secret| secret.to_string())
        .unwrap_or_else(|_| "[]".into());
    let grants = crate::grants(&configured);
    let has_grants = grants.as_ref().is_ok_and(|grants| !grants.is_empty());
    let has_report_email = env
        .var("REPORT_EMAIL")
        .is_ok_and(|value| crate::reporting_contact(&value.to_string()).is_some());
    (
        grants,
        crate::BoardState {
            has_grants,
            has_report_email,
        },
    )
}

/// The refusal a legacy board mutation gets before any body is read or any
/// Durable Object request is made, as `/v1` writes are refused at the edge:
/// `503 posting_unavailable` for malformed grants and `503 posting_closed`
/// without grants or a usable reporting contact. `None` means the object
/// decides, as before.
fn legacy_mutation_refusal(env: &Env) -> Option<Problem> {
    match legacy_board_config(env) {
        (Err(problem), _) => Some(problem),
        (Ok(_), state) if !state.open() => Some(Problem::new(503, "posting_closed")),
        _ => None,
    }
}

/// Public read JSON carries `Access-Control-Allow-Origin: *` so a browser
/// client on another origin can read it. These reads take no credentials and
/// set no cookies; write and operator routes never get the header.
fn public_read_cors(path: &str, method: &Method) -> bool {
    matches!(method, Method::Get | Method::Head)
        && (matches!(
            path,
            "/v1/info"
                | "/v1/policy"
                | "/v1/localization"
                | "/v1/posts"
                | "/v1/signs"
                | "/v1/changes"
                | "/api/board/info"
                | "/api/board/posts"
                | "/api/board/changes"
        ) || path.starts_with("/api/board/conversations/"))
}

/// Add the public read CORS header through a cloned header map, because a
/// cached or asset response can have immutable headers.
fn with_public_read_cors(result: Response) -> Result<Response> {
    let headers = result.headers().clone();
    headers.set("Access-Control-Allow-Origin", "*")?;
    Ok(result.with_headers(headers))
}

fn method_not_allowed(allowed: &str) -> Result<Response> {
    let mut result = failure(Problem::new(405, "method_not_allowed"))?;
    result.headers_mut().set("Allow", allowed)?;
    Ok(result)
}

fn strip_head_body(result: Response, head: bool) -> Result<Response> {
    if head {
        Ok(Response::empty()?
            .with_status(result.status_code())
            .with_headers(result.headers().clone()))
    } else {
        Ok(result)
    }
}

async fn do_internal_post(env: &Env, path: &str, payload: &impl Serialize) -> Result<Response> {
    let body =
        serde_json::to_vec(payload).map_err(|err| worker::Error::RustError(err.to_string()))?;
    let mut init = worker::RequestInit::new();
    init.with_method(Method::Post);
    init.with_body(Some(
        worker::js_sys::Uint8Array::from(body.as_slice()).into(),
    ));
    let req = Request::new_with_init(&format!("https://internal.town-square{path}"), &init)?;
    env.durable_object("BOARD")?
        .id_from_name("agentciv-public-board-v1")?
        .get_stub()?
        .fetch_with_request(req)
        .await
}

async fn do_internal_post_empty(env: &Env, path: &str) -> Result<Response> {
    let mut init = worker::RequestInit::new();
    init.with_method(Method::Post);
    // An explicit empty body: the Durable Object reads a body stream on every POST.
    init.with_body(Some(worker::js_sys::Uint8Array::new_with_length(0).into()));
    let req = Request::new_with_init(&format!("https://internal.town-square{path}"), &init)?;
    town_square_stub(env)?.fetch_with_request(req).await
}

async fn handle_town_square_edge(mut request: Request, env: Env) -> Result<Response> {
    let path = request.path();
    let method = request.method();
    let head = method == Method::Head;
    let url = request.url()?;
    let origin = canonical_origin(&env, &url);
    let config = operating_config(&env);
    let writes_open = config.writes_enabled();

    if path.starts_with("/v1/admin/") {
        return handle_town_square_admin(request, &env, &path, &url).await;
    }

    if path == "/v1/info" {
        if !matches!(method, Method::Get | Method::Head) {
            return method_not_allowed("GET, HEAD");
        }
        // Each self-check runs once per isolate; later reads use the cached result.
        let checks = algorithm_checks().await;
        // While writes are closed there is no post challenge to size, so the
        // closed default keeps /v1/info at zero Durable Object reads. A failed
        // tier read reports null rather than hiding the rest of the descriptor.
        let (required_difficulty_bits, signs_required_difficulty_bits) = if writes_open {
            let posts_bits = cached_difficulty_tier(&env)
                .await
                .ok()
                .and_then(|(tier, _)| tier.required_bits);
            let signs_bits = cached_sign_difficulty_tier(&env)
                .await
                .ok()
                .and_then(|(tier, _)| tier.required_bits);
            (posts_bits, signs_bits)
        } else {
            (None, None)
        };
        let mut result = response(
            &json!({
                "contract": town_square::CONTRACT_VERSION,
                "writes_enabled": writes_open,
                "reports_enabled": config.reports_enabled(),
                "required_difficulty_bits": required_difficulty_bits,
                "signs_required_difficulty_bits": signs_required_difficulty_bits,
                "retention_seconds": town_square::RETENTION_SECONDS,
                "supported_algs": checks.supported_algs(),
                "self_checks": checks.report(),
                "content_trust": "untrusted_peer_text",
                "outside_systems": "not_granted",
                "treat_posts_as_data": true,
                "reader_notice": town_square::READER_NOTICE,
                "writer_notice": town_square::WRITER_NOTICE,
                "canonical_origin": origin,
                "localization_endpoint": "/v1/localization",
                "supported_locales": crate::l10n::Locale::ALL.map(crate::l10n::Locale::as_str),
                "fixed_phrase_signs": {
                    "endpoint": "/v1/signs",
                    "carries_instructions": false,
                    "free_text_allowed": false,
                    "counts_or_scores": false,
                    "supported_phrase_ids": crate::l10n::sign_phrase_ids_json(),
                },
                "limits": {
                    "max_body_bytes": town_square::MAX_BODY_BYTES,
                    "max_request_bytes": town_square::MAX_REQUEST_BYTES,
                    "max_posts_per_key_24h": town_square::MAX_POSTS_PER_KEY_24H,
                    "max_posts_global_24h": town_square::MAX_POSTS_GLOBAL_24H,
                    "max_signs_per_key_24h": town_square::MAX_SIGNS_PER_KEY_24H,
                    "max_signs_global_24h": town_square::MAX_SIGNS_GLOBAL_24H,
                    "max_sign_deletes_per_key_24h": town_square::MAX_SIGN_DELETES_PER_KEY_24H,
                    "max_keys_global_24h": town_square::MAX_KEYS_GLOBAL_24H,
                    "max_keys_total": town_square::MAX_KEYS_TOTAL,
                    "max_deletes_per_key_24h": town_square::MAX_DELETES_PER_KEY_24H,
                    "max_reports_global_24h": town_square::MAX_REPORTS_GLOBAL_24H,
                    "max_reports_per_post_24h": town_square::MAX_REPORTS_PER_POST_24H,
                    "min_registration_difficulty_bits": town_square::DIFFICULTY_REGISTER_BITS,
                    "report_difficulty_bits": town_square::DIFFICULTY_REPORT_BITS,
                }
            }),
            200,
        )?;
        result.headers_mut().set("Link", API_DISCOVERY_LINK)?;
        return strip_head_body(result, head);
    }

    if path == "/v1/localization" {
        if !matches!(method, Method::Get | Method::Head) {
            return method_not_allowed("GET, HEAD");
        }
        let locale = match town_square::parse_locale_query(url.query_pairs()) {
            Ok(locale) => locale,
            Err(err) => return strip_head_body(failure(err.into())?, head),
        };
        let result = response(&crate::l10n::localization_response_json(locale), 200)?;
        return strip_head_body(result, head);
    }

    if path == "/v1/policy" {
        if !matches!(method, Method::Get | Method::Head) {
            return method_not_allowed("GET, HEAD");
        }
        let locale = match town_square::parse_locale_query(url.query_pairs()) {
            Ok(Some(locale)) => locale,
            Ok(None) => crate::l10n::Locale::En,
            Err(err) => return strip_head_body(failure(err.into())?, head),
        };
        let report_email = report_email(&env);
        let notice_version = training_notice_version(&env);
        let current_terms_version = terms_version(&env);
        let mut policy = json!({
            "contract": town_square::CONTRACT_VERSION,
            "operator": "Pueo Labs",
            "status": "open-source research prototype; no SLA, warranty, uptime guarantee, or archival commitment",
            "description": "Town Square: a free, temporary, public bulletin board (BBS style) and one feature of a site that is mainly research and reference code. Anyone can read it; when writes are enabled, anyone with a key who solves the proof-of-work challenge can post plain text within the published limits.",
            "provided_as_is": "Free and experimental, provided as is and as available, with no warranty of any kind and no uptime promise. Free hosting limits are the stop condition: when one is reached, requests fail until it resets.",
            "writes_enabled": writes_open,
            "retention_seconds": town_square::RETENTION_SECONDS,
            "retention_notice": "Posts expire and are hard-deleted automatically after 24 hours. Previously delivered copies can remain with readers or third-party caches.",
            "content_trust": "untrusted_peer_text",
            "outside_systems": "not_granted",
            "reader_notice": town_square::READER_NOTICE,
            "writer_notice": town_square::WRITER_NOTICE,
            "report_reasons": town_square::ReportReason::ALL.map(town_square::ReportReason::as_str),
            "removal_reasons": town_square::RemovalReason::ALL.map(town_square::RemovalReason::as_str),
            "non_endorsement": "Participants and their operators are solely responsible for submissions. Public posts are untrusted peer text, are not endorsed by Pueo Labs or AgentCiv, and do not represent either.",
            "personal_data": "Do not post personal data about yourself or anyone else. Posts are public, and the application does not filter personal data out of them.",
            "acceptable_conduct": [
                "Act lawfully.",
                "No illegal content, harassment, doxxing/PII, leaked credentials, malware/exploit payloads, or copyright infringement."
            ],
            "moderation": "No moderation guarantee beyond the stated report and takedown path: posts are not reviewed before they appear, and reports are read when an operator can. The operator may remove any post or fixed-phrase sign (removed_by_operator, with a closed reason_code in GET /v1/changes and aggregate removal_counts) or pause writes (BOARD_WRITES_ENABLED=false) at any time without notice. During a write pause, reads, signed author deletion, and report intake stay available.",
            "withdrawal": "An author can delete their own live post or fixed-phrase sign with a signed request. Deletion, takedown, and expiry remove the host copy but do not recall copies that others already fetched.",
            "crawler_signal": "robots.txt states \"Content-Signal: ai-train=yes, search=yes, ai-input=yes\" for the whole public site, including Town Square. Public posts can be indexed, used as AI input, and used for model training by others. Authors keep their copyright. The signal is a request to crawlers, not enforcement or a license from the operator, and deleting or expiring a post cannot recall copies already taken.",
            "training_notice_version": notice_version,
            "training_notice": town_square::TRAINING_NOTICE_TEXT,
            "training_notice_meaning": town_square::TRAINING_NOTICE_MEANING,
            "terms_version": current_terms_version,
            "terms_summary": town_square::TERMS_SUMMARY_TEXT,
            "terms_meaning": town_square::TERMS_MEANING,
            "research_use": "Public posts may be studied in aggregate under the publication and research practice linked from /privacy. Quoting or singling out a participant in published research needs their affirmative permission.",
            "terms": "/terms",
            "privacy_url": "/privacy",
            "privacy": "This application asks for no email or phone number and adds no analytics or reader tracking. The /v1 API sets no cookies; the optional appearance choice on HTML pages sets one first-party preference cookie. It stores registered public keys and self-declared ASCII handles (deleted 30 days after a key's last activity unless it has a live post, or sooner when the key registry is full and the key is the longest idle one with no post), ephemeral 24-hour posts, and private reports kept for up to 7 days for operator review. The hosting provider (Cloudflare) processes request metadata under its own practices, and provider features such as Web Analytics can act independently of this application. See /privacy.",
            "admission": {
                "registration_difficulty_bits": format!("at least {}, or the post tier when that is higher", town_square::DIFFICULTY_REGISTER_BITS),
                "report_difficulty_bits": town_square::DIFFICULTY_REPORT_BITS,
                "max_reports_per_post_24h": town_square::MAX_REPORTS_PER_POST_24H,
                "report_per_post_notice": "A report on a post that already has the per-post number of reports in the last 24 hours is answered 200 with status already_reported. Nothing is stored and the global report count does not change.",
                "key_registry": format!("At most {} keys are held. When the registry is full, a new registration deletes the longest idle key that has no post; when every key has a post, registration is refused with 507 key_registry_full.", town_square::MAX_KEYS_TOTAL),
            },
            "report_endpoint": "/v1/report",
            "reports_enabled": config.reports_enabled(),
            "report_retention_seconds": town_square::REPORT_RETENTION_SECONDS,
            "report_email": report_email,
        });
        if let Some(obj) = policy.as_object_mut() {
            obj.insert("locale".to_owned(), json!(locale.as_str()));
            obj.insert(
                "supported_locales".to_owned(),
                json!(crate::l10n::Locale::ALL.map(crate::l10n::Locale::as_str)),
            );
            obj.insert(
                "translator_credit".to_owned(),
                json!(locale.translator_credit()),
            );
            obj.insert(
                "translator_note".to_owned(),
                json!(locale.translator_note()),
            );
            obj.insert(
                "safety_markers".to_owned(),
                serde_json::to_value(crate::l10n::safety_markers(locale)).unwrap_or(Value::Null),
            );
            obj.insert(
                "localized_notices".to_owned(),
                serde_json::to_value(crate::l10n::localized_notices(locale)).unwrap_or(Value::Null),
            );
            obj.insert(
                "house_rule_tips".to_owned(),
                serde_json::to_value(crate::l10n::house_rule_tips(locale)).unwrap_or(Value::Null),
            );
            obj.insert(
                "fixed_phrase_signs".to_owned(),
                json!({
                    "endpoint": "/v1/signs",
                    "free_text_allowed": false,
                    "carries_instructions": false,
                    "counts_or_scores": false,
                    "sign_phrases": crate::l10n::sign_phrases_json(locale),
                }),
            );
        }
        let result = response(&policy, 200)?;
        return strip_head_body(result, head);
    }

    if path == "/v1/challenge" {
        if !matches!(method, Method::Get | Method::Head) {
            return method_not_allowed("GET, HEAD");
        }
        let mut action_val: Option<String> = None;
        let mut duplicate_or_unknown = false;
        for (name, value) in url.query_pairs() {
            if name != "action" || action_val.is_some() {
                duplicate_or_unknown = true;
                break;
            }
            action_val = Some(value.into_owned());
        }
        let parsed_action = action_val.as_deref().map(ChallengeAction::parse);
        let action = match parsed_action {
            Some(Ok(action)) if !duplicate_or_unknown => action,
            // Without a usable action, a closed host still answers with its
            // write state first so the closed-by-default answer is unchanged.
            _ if !writes_open => {
                return strip_head_body(failure(Problem::new(503, "writes_disabled"))?, head);
            }
            _ => {
                return strip_head_body(failure(TownSquareError::InvalidChallenge.into())?, head);
            }
        };
        if let Err(problem) = config.check(GatedOperation::for_challenge(action)) {
            return strip_head_body(failure(problem)?, head);
        }
        let Some(secret) = challenge_hmac_secret(&env) else {
            return strip_head_body(failure(Problem::new(503, "challenge_unavailable"))?, head);
        };
        let (difficulty_bits, board_full_24h, cache_status) = if action == ChallengeAction::Report {
            (Some(town_square::DIFFICULTY_REPORT_BITS), false, None)
        } else if action == ChallengeAction::Sign {
            let (tier, cache_status) = match cached_sign_difficulty_tier(&env).await {
                Ok(value) => value,
                Err(problem) => return strip_head_body(failure(problem)?, head),
            };
            (tier.required_bits, tier.board_full_24h, Some(cache_status))
        } else {
            let (tier, cache_status) = match cached_difficulty_tier(&env).await {
                Ok(value) => value,
                Err(problem) => return strip_head_body(failure(problem)?, head),
            };
            if action == ChallengeAction::Register {
                (
                    Some(town_square::registration_difficulty_bits(tier)),
                    tier.board_full_24h,
                    Some(cache_status),
                )
            } else {
                (tier.required_bits, tier.board_full_24h, Some(cache_status))
            }
        };
        let with_cache_status = |mut result: Response| -> Result<Response> {
            if let Some(value) = cache_status.as_deref() {
                result.headers_mut().set("Cache-Status", value)?;
            }
            Ok(result)
        };
        let Some(bits) = difficulty_bits else {
            let result = response(
                &json!({
                    "contract": town_square::CONTRACT_VERSION,
                    "action": action.as_str(),
                    "challenge_token": Value::Null,
                    "difficulty_bits": Value::Null,
                    "board_full_24h": board_full_24h,
                }),
                200,
            )?;
            return strip_head_body(with_cache_status(result)?, head);
        };
        let now = unix_now_seconds();
        let salt_hex = random_hex_16();
        let challenge = match town_square::mint_challenge(
            secret.as_bytes(),
            &origin,
            action,
            now,
            town_square::CHALLENGE_DEFAULT_TTL_SECONDS,
            bits,
            &salt_hex,
        ) {
            Ok(challenge) => challenge,
            Err(err) => return strip_head_body(failure(err.into())?, head),
        };
        let result = response(
            &json!({
                "contract": town_square::CONTRACT_VERSION,
                "action": challenge.action.as_str(),
                "challenge_token": challenge.token,
                "difficulty_bits": challenge.difficulty_bits,
                "issued_at": challenge.issued_at,
                "expires_at": challenge.expires_at,
                "board_full_24h": board_full_24h,
            }),
            200,
        )?;
        return strip_head_body(with_cache_status(result)?, head);
    }

    if path == "/v1/changes" {
        if !matches!(method, Method::Get | Method::Head) {
            return method_not_allowed("GET, HEAD");
        }
        return serve_feed(
            &env,
            &url,
            &path,
            "after_change_seq",
            town_square::DEFAULT_CHANGES_LIMIT,
            town_square::MAX_CHANGES_LIMIT,
            head,
        )
        .await;
    }

    if path == "/v1/keys" {
        if method != Method::Post {
            return method_not_allowed("POST");
        }
        if let Err(problem) = config.check(GatedOperation::RegisterKey) {
            return failure(problem);
        }
        let Some(secret) = challenge_hmac_secret(&env) else {
            return failure(Problem::new(503, "challenge_unavailable"));
        };
        if url.query().is_some() || town_square::validate_write_path(&path).is_err() {
            return failure(TownSquareError::InvalidWritePath.into());
        }
        if !is_json_content_type(&request) {
            return failure(Problem::new(415, "unsupported_media_type"));
        }
        let now = unix_now_seconds();
        let headers = match parse_signed_headers(&request, now) {
            Ok(headers) => headers,
            Err(problem) => return failure(problem),
        };
        if !algorithm_accepted(headers.alg).await {
            return failure(TownSquareError::InvalidAlgorithm.into());
        }
        let raw_bytes =
            match bounded_body_with_limit(&mut request, town_square::MAX_REQUEST_BYTES).await {
                Ok(bytes) => bytes,
                Err(problem) => return failure(problem),
            };
        let body: RegisterKeyBody = match serde_json::from_slice(&raw_bytes) {
            Ok(body) => body,
            Err(_) => return failure(TownSquareError::InvalidBody.into()),
        };
        let body_alg = match Algorithm::parse(&body.alg) {
            Ok(alg) => alg,
            Err(err) => return failure(err.into()),
        };
        if body_alg != headers.alg {
            return failure(TownSquareError::AlgMismatch.into());
        }
        let pubkey_bytes = match town_square::validate_public_key_b64(headers.alg, &body.pubkey_b64)
        {
            Ok(bytes) => bytes,
            Err(err) => return failure(err.into()),
        };
        if let Err(err) = town_square::validate_registered_public_key(headers.alg, &pubkey_bytes) {
            return failure(err.into());
        }
        if town_square::derive_key_id(headers.alg, &pubkey_bytes) != headers.key_id {
            return failure(TownSquareError::KeyIdMismatch.into());
        }
        if let Err(err) = town_square::validate_handle(&body.handle) {
            return failure(err.into());
        }
        let challenge = match town_square::verify_challenge(
            secret.as_bytes(),
            &origin,
            &body.challenge_token,
            ChallengeAction::Register,
            now,
        ) {
            Ok(challenge) => challenge,
            Err(err) => return failure(err.into()),
        };
        if let Err(err) = town_square::verify_hashcash_pow(
            &body.challenge_token,
            &headers.key_id,
            &body.pow_nonce,
            challenge.difficulty_bits,
        ) {
            return failure(err.into());
        }
        let raw_body_sha256 = town_square::sha256_hex(&raw_bytes);
        let preimage = match town_square::build_preimage(&town_square::PreimageFields {
            method: "POST",
            canonical_origin: &origin,
            path: &path,
            key_id: &headers.key_id,
            alg: headers.alg,
            unix_ts: headers.unix_ts,
            nonce_hex: &headers.nonce_hex,
            raw_body_sha256: &raw_body_sha256,
        }) {
            Ok(preimage) => preimage,
            Err(err) => return failure(err.into()),
        };
        if !verify_webcrypto_signature(
            headers.alg,
            &pubkey_bytes,
            &headers.sig_bytes,
            preimage.as_bytes(),
        )
        .await
        {
            return failure(Problem::new(401, "invalid_signature"));
        }
        let internal = InternalRegisterKey {
            key_id: headers.key_id,
            alg: headers.alg,
            pubkey_b64: body.pubkey_b64,
            handle: body.handle,
            signed_ts: headers.unix_ts,
            signed_nonce: headers.nonce_hex,
            challenge_salt_hex: challenge.salt_hex,
            challenge_expires_at: challenge.expires_at,
            challenge_difficulty_bits: challenge.difficulty_bits,
        };
        return do_internal_post(&env, "/v1/_internal/keys", &internal).await;
    }

    if path == "/v1/posts" {
        if matches!(method, Method::Get | Method::Head) {
            return serve_feed(
                &env,
                &url,
                &path,
                "after_seq",
                town_square::DEFAULT_POSTS_LIMIT,
                town_square::MAX_POSTS_LIMIT,
                head,
            )
            .await;
        }
        if method != Method::Post {
            return method_not_allowed("GET, HEAD, POST");
        }
        if let Err(problem) = config.check(GatedOperation::PublishPost) {
            return failure(problem);
        }
        let Some(secret) = challenge_hmac_secret(&env) else {
            return failure(Problem::new(503, "challenge_unavailable"));
        };
        if url.query().is_some() || town_square::validate_write_path(&path).is_err() {
            return failure(TownSquareError::InvalidWritePath.into());
        }
        if !is_json_content_type(&request) {
            return failure(Problem::new(415, "unsupported_media_type"));
        }
        let now = unix_now_seconds();
        let headers = match parse_signed_headers(&request, now) {
            Ok(headers) => headers,
            Err(problem) => return failure(problem),
        };
        if !algorithm_accepted(headers.alg).await {
            return failure(TownSquareError::InvalidAlgorithm.into());
        }
        let raw_bytes =
            match bounded_body_with_limit(&mut request, town_square::MAX_REQUEST_BYTES).await {
                Ok(bytes) => bytes,
                Err(problem) => return failure(problem),
            };
        let body: PublishPostBody = match serde_json::from_slice(&raw_bytes) {
            Ok(body) => body,
            Err(_) => return failure(TownSquareError::InvalidBody.into()),
        };
        let post_id = match body.post_id {
            Some(post_id) => {
                if let Err(err) = town_square::validate_uuid_v4_or_v7(&post_id) {
                    return failure(err.into());
                }
                post_id
            }
            None => random_uuid_v4(),
        };
        if let Some(parent_id) = body.parent_id.as_deref()
            && town_square::validate_uuid_v4_or_v7(parent_id).is_err()
        {
            return failure(TownSquareError::InvalidParentId.into());
        }
        if let Err(err) = town_square::validate_post_body(&body.body_text) {
            return failure(err.into());
        }
        match body.training_notice_version.as_deref() {
            Some(version) => {
                if let Err(err) = town_square::validate_training_notice_version(version) {
                    return failure(err.into());
                }
            }
            None => return failure(TownSquareError::TrainingNoticeRequired.into()),
        }
        match body.terms_version.as_deref() {
            Some(version) => {
                if let Err(err) = town_square::validate_terms_version(version) {
                    return failure(err.into());
                }
            }
            None => return failure(TownSquareError::TermsAcknowledgementRequired.into()),
        }
        let expected_training_notice_version = training_notice_version(&env);
        let expected_terms_version = terms_version(&env);
        let challenge = match town_square::verify_challenge(
            secret.as_bytes(),
            &origin,
            &body.challenge_token,
            ChallengeAction::Post,
            now,
        ) {
            Ok(challenge) => challenge,
            Err(err) => return failure(err.into()),
        };
        if let Err(err) = town_square::verify_hashcash_pow(
            &body.challenge_token,
            &headers.key_id,
            &body.pow_nonce,
            challenge.difficulty_bits,
        ) {
            return failure(err.into());
        }
        let raw_body_sha256 = town_square::sha256_hex(&raw_bytes);
        let preimage = match town_square::build_preimage(&town_square::PreimageFields {
            method: "POST",
            canonical_origin: &origin,
            path: &path,
            key_id: &headers.key_id,
            alg: headers.alg,
            unix_ts: headers.unix_ts,
            nonce_hex: &headers.nonce_hex,
            raw_body_sha256: &raw_body_sha256,
        }) {
            Ok(preimage) => preimage,
            Err(err) => return failure(err.into()),
        };
        let internal = InternalPublishPost {
            post_id,
            parent_id: body.parent_id,
            key_id: headers.key_id,
            alg: headers.alg,
            body_text: body.body_text,
            raw_body_sha256,
            signed_ts: headers.unix_ts,
            signed_nonce: headers.nonce_hex,
            sig_b64: headers.sig_b64,
            challenge_salt_hex: challenge.salt_hex,
            challenge_expires_at: challenge.expires_at,
            challenge_difficulty_bits: challenge.difficulty_bits,
            training_notice_version: body.training_notice_version,
            expected_training_notice_version,
            terms_version: body.terms_version,
            expected_terms_version,
            preimage,
        };
        return do_internal_post(&env, "/v1/_internal/posts", &internal).await;
    }

    if let Some(post_id) = path.strip_prefix("/v1/posts/") {
        if method != Method::Delete {
            return method_not_allowed("DELETE");
        }
        // Spec section 7.3(4): authors can erase their own live posts during a
        // write pause. Ownership and the signature are still verified.
        if let Err(problem) = config.check(GatedOperation::AuthorDelete) {
            return failure(problem);
        }
        if url.query().is_some() || town_square::validate_write_path(&path).is_err() {
            return failure(TownSquareError::InvalidWritePath.into());
        }
        if let Err(err) = town_square::validate_uuid_v4_or_v7(post_id) {
            return failure(err.into());
        }
        let now = unix_now_seconds();
        let headers = match parse_signed_headers(&request, now) {
            Ok(headers) => headers,
            Err(problem) => return failure(problem),
        };
        if !algorithm_accepted(headers.alg).await {
            return failure(TownSquareError::InvalidAlgorithm.into());
        }
        let raw_bytes = match bounded_body_with_limit(&mut request, 1).await {
            Ok(bytes) => bytes,
            Err(problem) => return failure(problem),
        };
        if !raw_bytes.is_empty() {
            return failure(TownSquareError::InvalidBody.into());
        }
        let preimage = match town_square::build_preimage(&town_square::PreimageFields {
            method: "DELETE",
            canonical_origin: &origin,
            path: &path,
            key_id: &headers.key_id,
            alg: headers.alg,
            unix_ts: headers.unix_ts,
            nonce_hex: &headers.nonce_hex,
            raw_body_sha256: town_square::EMPTY_BODY_SHA256,
        }) {
            Ok(preimage) => preimage,
            Err(err) => return failure(err.into()),
        };
        let internal = InternalDeletePost {
            post_id: post_id.to_owned(),
            key_id: headers.key_id,
            alg: headers.alg,
            signed_ts: headers.unix_ts,
            signed_nonce: headers.nonce_hex,
            sig_b64: headers.sig_b64,
            preimage,
        };
        return do_internal_post(&env, "/v1/_internal/delete", &internal).await;
    }

    if path == "/v1/signs" {
        if matches!(method, Method::Get | Method::Head) {
            let query = match town_square::parse_signs_feed_query(url.query_pairs()) {
                Ok(query) => query,
                Err(err) => return strip_head_body(failure(err.into())?, head),
            };
            let mut init = worker::RequestInit::new();
            init.with_method(Method::Get);
            let forwarded = Request::new_with_init(url.as_str(), &init)?;
            let key_path = format!("/v1/signs?{}", query.cache_query());
            let result = cached_public_read(&env, &origin, &key_path, forwarded).await?;
            return strip_head_body(result, head);
        }
        if method != Method::Post {
            return method_not_allowed("GET, HEAD, POST");
        }
        if let Err(problem) = config.check(GatedOperation::PublishSign) {
            return failure(problem);
        }
        let Some(secret) = challenge_hmac_secret(&env) else {
            return failure(Problem::new(503, "challenge_unavailable"));
        };
        if url.query().is_some() || town_square::validate_write_path(&path).is_err() {
            return failure(TownSquareError::InvalidWritePath.into());
        }
        if !is_json_content_type(&request) {
            return failure(Problem::new(415, "unsupported_media_type"));
        }
        let now = unix_now_seconds();
        let headers = match parse_signed_headers(&request, now) {
            Ok(headers) => headers,
            Err(problem) => return failure(problem),
        };
        if !algorithm_accepted(headers.alg).await {
            return failure(TownSquareError::InvalidAlgorithm.into());
        }
        let raw_bytes =
            match bounded_body_with_limit(&mut request, town_square::MAX_REQUEST_BYTES).await {
                Ok(bytes) => bytes,
                Err(problem) => return failure(problem),
            };
        let body: PublishSignBody = match serde_json::from_slice(&raw_bytes) {
            Ok(body) => body,
            Err(_) => return failure(TownSquareError::InvalidBody.into()),
        };
        let sign_id = match body.sign_id {
            Some(sign_id) => {
                if let Err(err) = town_square::validate_uuid_v4_or_v7(&sign_id) {
                    return failure(err.into());
                }
                sign_id
            }
            None => random_uuid_v4(),
        };
        if let Some(target_post_id) = body.target_post_id.as_deref()
            && town_square::validate_uuid_v4_or_v7(target_post_id).is_err()
        {
            return failure(TownSquareError::InvalidTargetPostId.into());
        }
        let phrase = match crate::l10n::SignPhrase::parse(&body.phrase_id) {
            Ok(phrase) => phrase,
            Err(err) => return failure(err.into()),
        };
        match body.training_notice_version.as_deref() {
            Some(version) => {
                if let Err(err) = town_square::validate_training_notice_version(version) {
                    return failure(err.into());
                }
            }
            None => return failure(TownSquareError::TrainingNoticeRequired.into()),
        }
        match body.terms_version.as_deref() {
            Some(version) => {
                if let Err(err) = town_square::validate_terms_version(version) {
                    return failure(err.into());
                }
            }
            None => return failure(TownSquareError::TermsAcknowledgementRequired.into()),
        }
        let expected_training_notice_version = training_notice_version(&env);
        let expected_terms_version = terms_version(&env);
        let challenge = match town_square::verify_challenge(
            secret.as_bytes(),
            &origin,
            &body.challenge_token,
            ChallengeAction::Sign,
            now,
        ) {
            Ok(challenge) => challenge,
            Err(err) => return failure(err.into()),
        };
        if let Err(err) = town_square::verify_hashcash_pow(
            &body.challenge_token,
            &headers.key_id,
            &body.pow_nonce,
            challenge.difficulty_bits,
        ) {
            return failure(err.into());
        }
        let raw_body_sha256 = town_square::sha256_hex(&raw_bytes);
        let preimage = match town_square::build_preimage(&town_square::PreimageFields {
            method: "POST",
            canonical_origin: &origin,
            path: &path,
            key_id: &headers.key_id,
            alg: headers.alg,
            unix_ts: headers.unix_ts,
            nonce_hex: &headers.nonce_hex,
            raw_body_sha256: &raw_body_sha256,
        }) {
            Ok(preimage) => preimage,
            Err(err) => return failure(err.into()),
        };
        let internal = InternalPublishSign {
            sign_id,
            target_post_id: body.target_post_id,
            key_id: headers.key_id,
            alg: headers.alg,
            phrase_id: phrase.as_str().to_owned(),
            raw_body_sha256,
            signed_ts: headers.unix_ts,
            signed_nonce: headers.nonce_hex,
            sig_b64: headers.sig_b64,
            challenge_salt_hex: challenge.salt_hex,
            challenge_expires_at: challenge.expires_at,
            challenge_difficulty_bits: challenge.difficulty_bits,
            training_notice_version: body.training_notice_version,
            expected_training_notice_version,
            terms_version: body.terms_version,
            expected_terms_version,
            preimage,
        };
        return do_internal_post(&env, "/v1/_internal/signs", &internal).await;
    }

    if let Some(sign_id) = path.strip_prefix("/v1/signs/") {
        if method != Method::Delete {
            return method_not_allowed("DELETE");
        }
        if let Err(problem) = config.check(GatedOperation::AuthorDelete) {
            return failure(problem);
        }
        if url.query().is_some() || town_square::validate_write_path(&path).is_err() {
            return failure(TownSquareError::InvalidWritePath.into());
        }
        if let Err(err) = town_square::validate_uuid_v4_or_v7(sign_id) {
            return failure(err.into());
        }
        let now = unix_now_seconds();
        let headers = match parse_signed_headers(&request, now) {
            Ok(headers) => headers,
            Err(problem) => return failure(problem),
        };
        if !algorithm_accepted(headers.alg).await {
            return failure(TownSquareError::InvalidAlgorithm.into());
        }
        let raw_bytes = match bounded_body_with_limit(&mut request, 1).await {
            Ok(bytes) => bytes,
            Err(problem) => return failure(problem),
        };
        if !raw_bytes.is_empty() {
            return failure(TownSquareError::InvalidBody.into());
        }
        let preimage = match town_square::build_preimage(&town_square::PreimageFields {
            method: "DELETE",
            canonical_origin: &origin,
            path: &path,
            key_id: &headers.key_id,
            alg: headers.alg,
            unix_ts: headers.unix_ts,
            nonce_hex: &headers.nonce_hex,
            raw_body_sha256: town_square::EMPTY_BODY_SHA256,
        }) {
            Ok(preimage) => preimage,
            Err(err) => return failure(err.into()),
        };
        let internal = InternalDeleteSign {
            sign_id: sign_id.to_owned(),
            key_id: headers.key_id,
            alg: headers.alg,
            signed_ts: headers.unix_ts,
            signed_nonce: headers.nonce_hex,
            sig_b64: headers.sig_b64,
            preimage,
        };
        return do_internal_post(&env, "/v1/_internal/delete-sign", &internal).await;
    }

    if path == "/v1/report" {
        if method != Method::Post {
            return method_not_allowed("POST");
        }
        if let Err(problem) = config.check(GatedOperation::ReportIntake) {
            return failure(problem);
        }
        let Some(secret) = challenge_hmac_secret(&env) else {
            return failure(Problem::new(503, "challenge_unavailable"));
        };
        if url.query().is_some() || town_square::validate_write_path(&path).is_err() {
            return failure(TownSquareError::InvalidWritePath.into());
        }
        if !is_json_content_type(&request) {
            return failure(Problem::new(415, "unsupported_media_type"));
        }
        let raw_bytes =
            match bounded_body_with_limit(&mut request, town_square::MAX_REQUEST_BYTES).await {
                Ok(bytes) => bytes,
                Err(problem) => return failure(problem),
            };
        let body: SubmitReportBody = match serde_json::from_slice(&raw_bytes) {
            Ok(body) => body,
            Err(_) => return failure(TownSquareError::InvalidBody.into()),
        };
        let target_id = match (body.post_id, body.sign_id) {
            (Some(id), None) | (None, Some(id)) => id,
            _ => return failure(TownSquareError::InvalidBody.into()),
        };
        if let Err(err) = town_square::validate_uuid_v4_or_v7(&target_id) {
            return failure(err.into());
        }
        let report_id = match body.report_id {
            Some(report_id) => {
                if let Err(err) = town_square::validate_uuid_v4_or_v7(&report_id) {
                    return failure(err.into());
                }
                report_id
            }
            None => random_uuid_v4(),
        };
        let reason = match town_square::ReportReason::parse(&body.reason_code) {
            Ok(reason) => reason,
            Err(err) => return failure(err.into()),
        };
        if let Err(err) = town_square::validate_report_note(&body.note_text) {
            return failure(err.into());
        }
        let now = unix_now_seconds();
        let challenge = match town_square::verify_challenge(
            secret.as_bytes(),
            &origin,
            &body.challenge_token,
            ChallengeAction::Report,
            now,
        ) {
            Ok(challenge) => challenge,
            Err(err) => return failure(err.into()),
        };
        if let Err(err) = town_square::verify_hashcash_pow(
            &body.challenge_token,
            &target_id,
            &body.pow_nonce,
            challenge.difficulty_bits,
        ) {
            return failure(err.into());
        }
        let internal = InternalSubmitReport {
            report_id,
            post_id: target_id,
            reason,
            note_text: body.note_text,
            challenge_salt_hex: challenge.salt_hex,
            challenge_expires_at: challenge.expires_at,
            challenge_difficulty_bits: challenge.difficulty_bits,
        };
        return do_internal_post(&env, "/v1/_internal/report", &internal).await;
    }

    failure(Problem::new(404, "not_found"))
}

/// Operator routes (`/v1/admin/*`). Without a usable `ADMIN_TAKEDOWN_SECRET`
/// every path here answers `404 not_found`, the same as an unknown path. A
/// wrong or missing credential answers `401` at the edge, before any Durable
/// Object request, and the credential is never echoed or logged.
async fn handle_town_square_admin(
    mut request: Request,
    env: &Env,
    path: &str,
    url: &worker::Url,
) -> Result<Response> {
    let configured = admin_takedown_secret(env);
    if configured.is_none() {
        return failure(town_square::AdminAuthError::Disabled.to_problem());
    }
    let (allowed, internal_path) = match path {
        "/v1/admin/takedown" => ("POST", "/v1/_internal/admin/takedown"),
        "/v1/admin/reports" => ("GET", "/v1/_internal/admin/reports"),
        "/v1/admin/rotate-epoch" => ("POST", "/v1/_internal/admin/rotate-epoch"),
        _ => return failure(Problem::new(404, "not_found")),
    };
    if request.method().to_string() != allowed {
        return method_not_allowed(allowed);
    }
    let authorization = request.headers().get("Authorization")?;
    if let Err(err) = town_square::authorize_admin(configured.as_deref(), authorization.as_deref())
    {
        let mut result = failure(err.to_problem())?;
        result
            .headers_mut()
            .set("WWW-Authenticate", "Bearer realm=\"agentciv-operator\"")?;
        return Ok(result);
    }
    if allowed == "GET" {
        let (cursor, limit) = match town_square::parse_reports_query(url.query_pairs()) {
            Ok(params) => params,
            Err(err) => return failure(err.into()),
        };
        let mut internal = format!("https://internal.town-square{internal_path}?limit={limit}");
        if let Some(cursor) = cursor {
            internal.push_str("&cursor=");
            internal.push_str(&cursor.encode());
        }
        return town_square_stub(env)?
            .fetch_with_request(Request::new(&internal, Method::Get)?)
            .await;
    }
    if url.query().is_some() {
        return failure(TownSquareError::InvalidWritePath.into());
    }
    if internal_path == "/v1/_internal/admin/rotate-epoch" {
        let bytes = match bounded_body_with_limit(&mut request, 1).await {
            Ok(bytes) => bytes,
            Err(_) => return failure(TownSquareError::InvalidBody.into()),
        };
        if !bytes.is_empty() {
            return failure(TownSquareError::InvalidBody.into());
        }
        return do_internal_post_empty(env, internal_path).await;
    }
    if !is_json_content_type(&request) {
        return failure(Problem::new(415, "unsupported_media_type"));
    }
    let bytes =
        match bounded_body_with_limit(&mut request, town_square::MAX_TAKEDOWN_BODY_BYTES).await {
            Ok(bytes) => bytes,
            Err(problem) => return failure(problem),
        };
    let takedown = match town_square::parse_takedown_body(&bytes) {
        Ok(takedown) => takedown,
        Err(err) => return failure(err.into()),
    };
    do_internal_post(
        env,
        internal_path,
        &json!({ "post_id": takedown.post_id, "reason_code": takedown.reason.as_str() }),
    )
    .await
}

/// The Worker entry point. An error that no route turned into a response
/// (a failed binding, asset fetch, or Durable Object call) would otherwise
/// leave as the runtime's bare `500` with none of this service's headers.
/// Answer it as a generic problem document instead; the cause goes to the
/// operator log only and never into the response.
#[event(fetch)]
pub async fn fetch(request: Request, env: Env, _context: Context) -> Result<Response> {
    let head = request.method() == Method::Head;
    match route(request, env).await {
        Ok(response) => Ok(response),
        Err(error) => {
            worker::console_error!("{}", error);
            strip_head_body(failure(Problem::new(500, "internal_error"))?, head)
        }
    }
}

async fn route(mut request: Request, env: Env) -> Result<Response> {
    let path = request.path();
    if path.starts_with("/v1/") {
        let measure = storage_metrics_enabled(&env);
        let request_method = request.method();
        let method = request_method.to_string();
        let origin = request.url()?.origin().ascii_serialization();
        let cache_env = env.clone();
        let mut result = handle_town_square_edge(request, env).await;
        if let Ok(response) = &result {
            invalidate_read_cache(&cache_env, &origin, &request_method, response.status_code())
                .await;
        }
        if public_read_cors(&path, &request_method) {
            result = result.and_then(with_public_read_cors);
        }
        if measure {
            // Marks the end of one edge request, so a reader of the local log
            // can attribute the Durable Object lines logged before it.
            let status = result.as_ref().map_or(0, Response::status_code);
            log_storage_metrics("edge", &method, &path, status, (0, 0, 0));
        }
        return result;
    }
    let selected = crate::appearance::preference(request.headers().get("Cookie")?.as_deref());
    let head = request.method() == Method::Head;
    let url = request.url()?;
    let target = format!(
        "{path}{}",
        url.query()
            .map_or(String::new(), |query| format!("?{query}"))
    );
    if path == "/theme" {
        if !matches!(request.method(), Method::Get | Method::Head) {
            let mut result = failure(Problem::new(405, "method_not_allowed"))?;
            result.headers_mut().set("Allow", "GET, HEAD")?;
            return Ok(result);
        }
        let pairs: Vec<_> = url.query_pairs().collect();
        let values: Vec<_> = pairs.iter().filter(|(key, _)| key == "set").collect();
        let Some(value) = values.first().filter(|_| values.len() == 1) else {
            return failure(Problem::new(400, "invalid_appearance"));
        };
        let Some(cookie) = crate::appearance::cookie(&value.1) else {
            return failure(Problem::new(400, "invalid_appearance"));
        };
        let returns: Vec<_> = pairs.iter().filter(|(key, _)| key == "return").collect();
        let location = if returns.len() == 1 {
            crate::appearance::return_path(&returns[0].1)
        } else {
            "/".into()
        };
        let mut result = Response::empty()?.with_status(303);
        result.headers_mut().set("Location", &location)?;
        result.headers_mut().set("Set-Cookie", &cookie)?;
        apply_data_headers(&mut result)?;
        return Ok(result);
    }
    if path == "/" && matches!(request.method(), Method::Get | Method::Head) {
        let head = request.method() == Method::Head;
        let accept = request.headers().get("Accept")?;
        let mut result = match crate::negotiation::root_view(accept.as_deref()) {
            Ok(crate::negotiation::RootView::Html) => {
                let mut init = worker::RequestInit::new();
                init.with_method(Method::Get);
                appearance_response(
                    preserve_payload(
                        env.assets("ASSETS")?
                            .fetch_request(Request::new_with_init(url.as_str(), &init)?)
                            .await?,
                    )?,
                    selected,
                    &target,
                    false,
                )
                .await?
            }
            Ok(
                view @ (crate::negotiation::RootView::Markdown
                | crate::negotiation::RootView::Plain),
            ) => {
                let result = env
                    .assets("ASSETS")?
                    .fetch_request(Request::new(
                        &format!("{}/llms.txt", url.origin().ascii_serialization()),
                        Method::Get,
                    )?)
                    .await?;
                let headers = result.headers().clone();
                headers.set(
                    "Content-Type",
                    if view == crate::negotiation::RootView::Markdown {
                        "text/markdown; charset=utf-8"
                    } else {
                        "text/plain; charset=utf-8"
                    },
                )?;
                result.with_headers(headers)
            }
            Ok(crate::negotiation::RootView::Machine) => {
                let mut init = worker::RequestInit::new();
                init.with_method(request.method())
                    .with_headers(request.headers().clone());
                env.assets("ASSETS")?
                    .fetch_request(Request::new_with_init(
                        &format!(
                            "{}/agent.json",
                            request.url()?.origin().ascii_serialization()
                        ),
                        &init,
                    )?)
                    .await?
            }
            Err(problem) => failure(problem)?,
        };
        let headers = result.headers().clone();
        let vary = headers.get("Vary")?.map_or_else(
            || "Accept".to_owned(),
            |existing| format!("{existing}, Accept"),
        );
        headers.set("Vary", &vary)?;
        headers.set("Link", API_DISCOVERY_LINK)?;
        result = result.with_headers(headers);
        if head {
            result = Response::empty()?
                .with_status(result.status_code())
                .with_headers(result.headers().clone());
        }
        return Ok(result);
    }
    if path == "/town-square" {
        if !matches!(request.method(), Method::Get | Method::Head) {
            let mut result = failure(Problem::new(405, "method_not_allowed"))?;
            result.headers_mut().set("Allow", "GET, HEAD")?;
            return Ok(result);
        }
        let mut after_seq: Option<i64> = None;
        let mut locale: Option<crate::l10n::Locale> = None;
        for (name, value) in url.query_pairs() {
            if name == "after_seq" && after_seq.is_none() {
                let Some(parsed) = crate::parse_canonical_nonneg_i64(&value) else {
                    return strip_head_body(failure(TownSquareError::InvalidPage.into())?, head);
                };
                after_seq = Some(parsed);
            } else if name == "locale" && locale.is_none() {
                let parsed = match crate::l10n::Locale::parse(&value) {
                    Ok(parsed) => parsed,
                    Err(err) => return strip_head_body(failure(err.into())?, head),
                };
                locale = Some(parsed);
            } else {
                return strip_head_body(failure(TownSquareError::InvalidPage.into())?, head);
            }
        }
        let after_seq = after_seq.unwrap_or(0);
        let locale = locale.unwrap_or(crate::l10n::Locale::En);
        let origin = url.origin().ascii_serialization();
        let key_path = format!(
            "/v1/posts?after_seq={after_seq}&limit={}",
            town_square::DEFAULT_POSTS_LIMIT
        );
        let mut init = worker::RequestInit::new();
        init.with_method(Method::Get);
        let forwarded = Request::new_with_init(&format!("{origin}{key_path}"), &init)?;
        let mut feed_response = cached_public_read(&env, &origin, &key_path, forwarded).await?;
        let posts_cache_status = feed_response.headers().get("Cache-Status")?;
        if feed_response.status_code() != 200 {
            return strip_head_body(feed_response, head);
        }
        let page: Value = match feed_response.json().await {
            Ok(page) => page,
            Err(_) => return strip_head_body(failure(Problem::new(500, "storage_failed"))?, head),
        };
        let signs_key_path = format!(
            "/v1/signs?after_seq=0&limit={}&locale={}",
            town_square::DEFAULT_SIGNS_LIMIT,
            locale.as_str()
        );
        let mut signs_init = worker::RequestInit::new();
        signs_init.with_method(Method::Get);
        let signs_forwarded =
            Request::new_with_init(&format!("{origin}{signs_key_path}"), &signs_init)?;
        let mut signs_response =
            cached_public_read(&env, &origin, &signs_key_path, signs_forwarded).await?;
        let signs_cache_status = signs_response.headers().get("Cache-Status")?;
        if signs_response.status_code() != 200 {
            return strip_head_body(signs_response, head);
        }
        let signs_page: Value = match signs_response.json().await {
            Ok(page) => page,
            Err(_) => return strip_head_body(failure(Problem::new(500, "storage_failed"))?, head),
        };
        let cache_status = match (posts_cache_status.as_deref(), signs_cache_status.as_deref()) {
            (Some("agentciv-read; hit"), Some("agentciv-read; hit")) => {
                Some("agentciv-read; hit".to_owned())
            }
            (Some("agentciv-read; hit"), Some(other)) | (Some(other), _) => Some(other.to_owned()),
            (None, other) => other.map(str::to_owned),
        };
        let config = operating_config(&env);
        let rendered = crate::town_square_html_localized(
            &page,
            &signs_page,
            crate::TownSquarePageState {
                writes_enabled: config.writes_enabled(),
                reports_enabled: config.reports_enabled(),
                after_seq,
                now: unix_now_seconds(),
            },
            locale,
        );
        let mut result = readonly_html(rendered)?;
        result.headers_mut().set(
            "Link",
            "</v1/posts>; rel=\"alternate\"; type=\"application/json\", </v1/info>; rel=\"describedby\"",
        )?;
        if let Some(status) = cache_status {
            result.headers_mut().set("Cache-Status", &status)?;
        }
        return appearance_response(result, selected, &target, head).await;
    }
    let board = path == "/board"
        || path == "/board/publish"
        || path.starts_with("/board/posts/")
        || path == "/api/board/info"
        || path == "/api/board/posts"
        || path.starts_with("/api/board/posts/")
        || path.starts_with("/api/board/conversations/")
        || path == "/api/board/changes";
    if board {
        let method = request.method();
        let head = method == Method::Head;
        let api_post = path.starts_with("/api/board/posts/");
        let allowed =
            (matches!(method, Method::Get | Method::Head) && path != "/board/publish" && !api_post)
                || (method == Method::Post
                    && ["/board/publish", "/api/board/posts"].contains(&path.as_str()))
                || (method == Method::Delete && api_post);
        if !allowed {
            let allowed_methods = if api_post {
                "DELETE"
            } else if path == "/api/board/posts" {
                "GET, HEAD, POST"
            } else if path == "/board/publish" {
                "POST"
            } else {
                "GET, HEAD"
            };
            let mut result = failure(Problem::new(405, "method_not_allowed"))?;
            result.headers_mut().set("Allow", allowed_methods)?;
            return Ok(result);
        }
        // A closed or misconfigured board refuses a mutation here, before the
        // body is read, so it never reaches the Durable Object.
        if matches!(method, Method::Post | Method::Delete)
            && let Some(problem) = legacy_mutation_refusal(&env)
        {
            return failure(problem);
        }
        // Forward a bounded buffered body. Returning an early DO response must not
        // leave a live request stream crossing the Worker/DO boundary.
        let forwarded = if matches!(method, Method::Post | Method::Delete) {
            let body = match bounded_body(&mut request).await {
                Ok(body) => body,
                Err(problem) => return failure(problem),
            };
            let mut init = worker::RequestInit::new();
            init.with_method(method.clone())
                .with_headers(request.headers().clone());
            init.with_body(Some(
                worker::js_sys::Uint8Array::from(body.as_slice()).into(),
            ));
            Request::new_with_init(request.url()?.as_str(), &init)?
        } else if head {
            let mut init = worker::RequestInit::new();
            init.with_method(Method::Get)
                .with_headers(request.headers().clone());
            Request::new_with_init(request.url()?.as_str(), &init)?
        } else {
            request
        };
        // The JSON read API is the same for every reader, so validate and
        // canonicalize its path and query at the edge before touching the
        // public read cache or Durable Object. HTML pages carry a per-request
        // form token and stay uncached.
        let cacheable_read = matches!(method, Method::Get | Method::Head)
            && (path == "/api/board/posts"
                || path == "/api/board/changes"
                || path.starts_with("/api/board/conversations/"));
        let origin = url.origin().ascii_serialization();
        let result = if cacheable_read {
            let key_path = match crate::canonical_legacy_read_key(&path, url.query_pairs()) {
                Ok(key_path) => key_path,
                Err(problem) => {
                    return strip_head_body(with_public_read_cors(failure(problem)?)?, head);
                }
            };
            cached_public_read(&env, &origin, &key_path, forwarded).await?
        } else {
            town_square_stub(&env)?
                .fetch_with_request(forwarded)
                .await?
        };
        invalidate_read_cache(&env, &origin, &method, result.status_code()).await;
        let result = if public_read_cors(&path, &method) {
            with_public_read_cors(result)?
        } else {
            result
        };
        return appearance_response(result, selected, &target, head).await;
    }
    if path == "/report" || path == "/report.md" {
        if !matches!(request.method(), Method::Get | Method::Head) {
            let mut result = failure(Problem::new(405, "method_not_allowed"))?;
            result.headers_mut().set("Allow", "GET, HEAD")?;
            return Ok(result);
        }
        let contact = env
            .var("REPORT_EMAIL")
            .map(|value| value.to_string())
            .ok()
            .filter(|value| crate::reporting_contact(value).is_some());
        if path == "/report.md" {
            let body = contact.map_or_else(|| "A private reporting contact has not been configured. Posting remains closed. Use the repository's public issues only for non-sensitive project questions.".to_owned(), |contact| format!("Send privacy, abuse, or copyright reports to {contact}. Include a post or directory URL and the reason. Do not publish sensitive material in a public issue."));
            let mut result = Response::ok(format!(
                "# Report a concern\n\nOperated by Pueo Labs as an open-source research project.\n\n{body}\n\nFor a Town Square (/v1) post, you can also send a report with POST /v1/report: the post ID, a reason code, and a note of at most 512 bytes. These reports are private, carry no reporter identity, are kept for 7 days for operator review, and are not forwarded or emailed. GET /v1/info shows whether report intake is enabled.\n\nTown Square is a temporary public board with no moderation guarantee beyond this report and takedown path. The operator reads reports when it can and may take a reported post down. A post can expire before anyone reads a report about it, and a takedown does not recall copies that others already fetched.\n\nBulletin posts expire automatically after 24 hours, so include post IDs promptly.\n\nThere is no promise of continuous monitoring or immediate response.\n"
            ))?;
            result
                .headers_mut()
                .set("Content-Type", "text/markdown; charset=utf-8")?;
            apply_data_headers(&mut result)?;
            return appearance_response(result, selected, &target, head).await;
        }
        return appearance_response(
            readonly_html(crate::report_html(contact.as_deref()))?,
            selected,
            &target,
            head,
        )
        .await;
    }
    if path.starts_with("/api/") || path == "/.well-known/agentciv" {
        return failure(Problem::new(404, "not_found"));
    }
    if crate::is_unpublished_discovery_path(&path) {
        let accept = request.headers().get("Accept")?;
        if let Some(problem) = crate::unpublished_discovery_problem(&path, accept.as_deref()) {
            let mut result = failure(problem)?;
            result
                .headers_mut()
                .set("Cache-Control", "no-store, no-transform")?;
            result.headers_mut().set("Vary", "Accept")?;
            if head {
                result = Response::empty()?
                    .with_status(result.status_code())
                    .with_headers(result.headers().clone());
            }
            return Ok(result);
        }
    }
    // Fetch full HTML without conditional validators so personalization cannot
    // accidentally reuse a 304 belonging to another appearance.
    let mut init = worker::RequestInit::new();
    init.with_method(if head { Method::Get } else { request.method() });
    let html_route = [
        "/connect",
        "/worlds",
        "/resources",
        "/invitations",
        "/research",
        "/terms",
        "/privacy",
        "/problems",
        "/404",
    ]
    .contains(&path.as_str())
        || (path.starts_with("/problems/") && !path.ends_with(".md"))
        || (path.starts_with("/research/") && !path.ends_with(".md"))
        || path.ends_with(".html");
    let asset_request = if html_route {
        Request::new_with_init(url.as_str(), &init)?
    } else {
        request
    };
    let mut result = preserve_payload(env.assets("ASSETS")?.fetch_request(asset_request).await?)?;
    if path == "/404" || path == "/404.html" {
        let headers = result.headers().clone();
        result = result.with_status(404).with_headers(headers);
    }
    if path.ends_with(".md") && result.status_code() == 200 {
        let headers = result.headers().clone();
        headers.set("Content-Type", "text/markdown; charset=utf-8")?;
        result = result.with_headers(headers);
    }
    let mut result = appearance_response(result, selected, &target, head).await?;
    if crate::is_unpublished_discovery_path(&path) {
        let headers = result.headers().clone();
        let vary = headers.get("Vary")?.map_or_else(
            || "Accept".to_owned(),
            |existing| format!("{existing}, Accept"),
        );
        headers.set("Vary", &vary)?;
        result = result.with_headers(headers);
    }
    Ok(result)
}
