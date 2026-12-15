//! Checks for the hand-maintained cryptography bill of materials.
//!
//! `release/CBOM.cdx.json` is a CycloneDX 1.7 document that lists one
//! cryptographic-asset component per algorithm (or protocol, or credential) on
//! each surface of the inventory table in `docs/POST_QUANTUM.md`. This module
//! validates it against the narrow local profile `release/cbom-profile.schema.json`
//! and keeps it in step with the inventory table, the seal `alg` enums, and the
//! crypto crate versions in `Cargo.lock`. It does not validate against the full
//! CycloneDX schema, and it does not show that any listed algorithm is secure.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::{CheckResult, parse_json_no_duplicate_keys, read_json};

const CBOM: &str = "release/CBOM.cdx.json";
const PROFILE: &str = "release/cbom-profile.schema.json";
const INVENTORY_DOC: &str = "docs/POST_QUANTUM.md";
const INVENTORY_HEADING: &str = "## Crypto surface inventory";
const LATEST_RELEASE_PREFIX: &str = "The latest published release is `";
const LOCK: &str = "Cargo.lock";
const SEAL_SURFACE: &str = "Archive seal verification";

const SURFACE: &str = "agentciv:surface";
const CLASS: &str = "agentciv:class";
const STATUS: &str = "agentciv:status";
const LATEST_RELEASE: &str = "agentciv:latest-release";

/// CBOM component name, and the spellings that count as naming it in the
/// inventory row. Algorithm assets are matched in the Algorithms cell; protocol
/// and credential assets in the Surface or Algorithms cell.
const SPELLINGS: &[(&str, &[&str])] = &[
    ("Ed25519", &["Ed25519"]),
    ("ML-DSA-44", &["ML-DSA-44"]),
    ("ML-DSA-65", &["ML-DSA-65"]),
    (
        "ML-DSA-65-Ed25519-SHA-512",
        &["RFC 10073", "ed25519+ml-dsa-65"],
    ),
    (
        "SLH-DSA-SHA2-128s",
        &["slh-dsa-sha2-128s", "SLH-DSA-SHA2-128s"],
    ),
    ("SHA-256", &["SHA-256"]),
    ("HMAC-SHA-256", &["HMAC-SHA256", "HMAC-SHA-256"]),
    ("x25519", &["X25519"]),
    ("X25519MLKEM768", &["X25519MLKEM768"]),
    ("AES-128-GCM", &["AES-128-GCM"]),
    ("AES-256-GCM", &["AES-256-GCM"]),
    ("SHA-384", &["SHA-384"]),
    ("ECDSA-P-256-SHA-256", &["ECDSA P-256"]),
    ("ECDSA", &["ECDSA"]),
    ("TLS", &["TLS"]),
    ("MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519", &["0x0001"]),
    (
        "MLS_128_MLKEM768X25519_AES128GCM_SHA256_Ed25519",
        &["0x0010"],
    ),
    ("MLS_192_MLKEM768_AES256GCM_SHA384_MLDSA65", &["0x0021"]),
    ("ML-KEM-768", &["ML-KEM-768"]),
    ("X-Wing", &["X-Wing"]),
    ("Bearer token", &["Shared secret tokens"]),
    ("XChaCha20-Poly1305", &["XChaCha20-Poly1305"]),
    ("Argon2id", &["Argon2id"]),
];

/// Schema `alg` value and the CBOM algorithm name it denotes.
const ALGS: &[(&str, &str)] = &[
    ("ed25519", "Ed25519"),
    ("ml-dsa-44", "ML-DSA-44"),
    ("ml-dsa-65", "ML-DSA-65"),
    ("ed25519+ml-dsa-65", "ML-DSA-65-Ed25519-SHA-512"),
    ("slh-dsa-sha2-128s", "SLH-DSA-SHA2-128s"),
];

/// A schema `alg` enum: its file, its JSON path, and the inventory surface whose
/// algorithm assets must be exactly the enum's values (together with any other
/// enum tied to the same surface). `None` only requires each value to appear as
/// an algorithm asset somewhere in the CBOM.
struct AlgEnum {
    path: &'static str,
    pointer: &'static [&'static str],
    surface: Option<&'static str>,
}

const ALG_ENUMS: &[AlgEnum] = &[
    AlgEnum {
        path: "schemas/archive-seal.schema.json",
        pointer: &["properties", "alg", "enum"],
        surface: Some(SEAL_SURFACE),
    },
    AlgEnum {
        path: "schemas/archive-seal-renewal.schema.json",
        pointer: &["properties", "alg", "enum"],
        surface: Some("Seal renewal chains and weak-algorithm policy"),
    },
    AlgEnum {
        path: "schemas/archive-seal-key.schema.json",
        pointer: &["properties", "alg", "enum"],
        surface: Some("Archive seal and renewal issuing"),
    },
    AlgEnum {
        path: "schemas/file-seal.schema.json",
        pointer: &["properties", "alg", "enum"],
        surface: Some("Release manifest seals"),
    },
    AlgEnum {
        path: "schemas/release-keys.schema.json",
        pointer: &["properties", "keys", "items", "properties", "alg", "enum"],
        surface: Some("Release manifest seals"),
    },
    AlgEnum {
        path: "schemas/release-key-statement.schema.json",
        pointer: &["properties", "key", "properties", "alg", "enum"],
        surface: Some("Release manifest seals"),
    },
    AlgEnum {
        path: "schemas/peer-referral.schema.json",
        pointer: &["properties", "alg", "enum"],
        surface: Some("Peer referrals"),
    },
    AlgEnum {
        path: "schemas/peer-referral-revocation.schema.json",
        pointer: &["properties", "alg", "enum"],
        surface: Some("Peer referrals"),
    },
    AlgEnum {
        path: "schemas/grant-credential.schema.json",
        pointer: &["properties", "alg", "enum"],
        surface: Some("Signed grant credentials"),
    },
    AlgEnum {
        path: "schemas/grant-credential.schema.json",
        pointer: &["properties", "grantee_key", "properties", "alg", "enum"],
        surface: Some("Signed grant credentials"),
    },
    AlgEnum {
        path: "schemas/checkpoint-head.schema.json",
        pointer: &["$defs", "signature", "properties", "alg", "enum"],
        surface: Some("Signed checkpoint heads"),
    },
    AlgEnum {
        path: "schemas/world.schema.json",
        pointer: &[
            "properties",
            "checkpoints",
            "properties",
            "signed_head",
            "properties",
            "keys",
            "items",
            "properties",
            "alg",
            "enum",
        ],
        surface: Some("Signed checkpoint heads"),
    },
    AlgEnum {
        path: "schemas/peer-list.schema.json",
        pointer: &["$defs", "signature", "properties", "alg", "enum"],
        surface: Some("Signed peer lists (verification)"),
    },
    AlgEnum {
        path: "schemas/room-key-rotations.schema.json",
        pointer: &["$defs", "signature", "properties", "alg", "enum"],
        surface: Some("Signed peer lists (verification)"),
    },
    AlgEnum {
        path: "schemas/world.schema.json",
        pointer: &[
            "properties",
            "room_keys",
            "items",
            "properties",
            "alg",
            "enum",
        ],
        surface: Some("Signed peer list serving (Rust host)"),
    },
    AlgEnum {
        path: "schemas/archive-seal-policy.schema.json",
        pointer: &[
            "properties",
            "weak_algorithms",
            "items",
            "properties",
            "alg",
            "enum",
        ],
        surface: None,
    },
    AlgEnum {
        path: "schemas/archive-seal-policy.schema.json",
        pointer: &[
            "properties",
            "required_seal_keys",
            "items",
            "properties",
            "alg",
            "enum",
        ],
        surface: None,
    },
    AlgEnum {
        path: "schemas/postcard.schema.json",
        pointer: &[
            "properties",
            "detached_signature",
            "properties",
            "alg",
            "enum",
        ],
        surface: None,
    },
    AlgEnum {
        path: "schemas/world.schema.json",
        pointer: &[
            "properties",
            "authentication",
            "properties",
            "signature",
            "properties",
            "algorithms",
            "items",
            "enum",
        ],
        surface: None,
    },
];

/// Crates whose every locked version must be listed as a CBOM library.
const CRYPTO_CRATES: &[&str] = &[
    "argon2",
    "aws-lc-rs",
    "chacha20poly1305",
    "ed25519-dalek",
    "fips205",
    "ml-dsa",
    "ml-kem",
    "openmls",
    "openmls_libcrux_crypto",
    "rustls",
    "sha2",
    "slh-dsa",
];

struct Row {
    line: usize,
    surface: String,
    algorithms: String,
    implemented: String,
    released: String,
    deployed: String,
}

struct Asset {
    reference: String,
    name: String,
    asset_type: String,
    oid: Option<String>,
    crypto_refs: Vec<String>,
    surfaces: Vec<String>,
    classes: usize,
    statuses: Vec<String>,
}

impl Asset {
    fn has(&self, status: &str) -> bool {
        self.statuses.iter().any(|s| s == status)
    }

    fn surface(&self) -> Option<&str> {
        match self.surfaces.as_slice() {
            [one] => Some(one),
            _ => None,
        }
    }
}

struct Library {
    reference: String,
    name: String,
    version: String,
    purl: String,
    /// CycloneDX `scope: excluded`: locked in Cargo.lock but linked by no build.
    excluded: bool,
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn split_row(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

/// Read the inventory table under its heading. Returns the rows and any
/// structural problems.
fn parse_inventory(doc: &str) -> (Vec<Row>, Vec<String>) {
    let mut issues = Vec::new();
    let lines: Vec<&str> = doc.lines().collect();
    let Some(start) = lines.iter().position(|l| l.trim() == INVENTORY_HEADING) else {
        issues.push(format!(
            "{INVENTORY_DOC}: missing the `{INVENTORY_HEADING}` heading"
        ));
        return (Vec::new(), issues);
    };
    let table: Vec<(usize, &str)> = lines
        .iter()
        .enumerate()
        .skip(start + 1)
        .skip_while(|(_, l)| !l.trim_start().starts_with('|'))
        .take_while(|(_, l)| l.trim_start().starts_with('|'))
        .map(|(i, l)| (i + 1, *l))
        .collect();
    if table.len() < 3 {
        issues.push(format!(
            "{INVENTORY_DOC}: the inventory table needs a header, a separator, and at least one row"
        ));
        return (Vec::new(), issues);
    }
    let header = split_row(table[0].1);
    let column = |name: &str| header.iter().position(|cell| cell == name);
    let columns = [
        "Surface",
        "Algorithms",
        "Implemented and tested",
        "Released",
        "Deployed",
    ]
    .map(|name| (name, column(name)));
    let missing: Vec<&str> = columns
        .iter()
        .filter(|(_, index)| index.is_none())
        .map(|(name, _)| *name)
        .collect();
    if !missing.is_empty() {
        issues.push(format!(
            "{INVENTORY_DOC}: the inventory table is missing column(s): {}",
            missing.join(", ")
        ));
        return (Vec::new(), issues);
    }
    let [surface, algorithms, implemented, released, deployed] =
        columns.map(|(_, index)| index.unwrap_or_default());
    let mut rows = Vec::new();
    for (line, raw) in &table[2..] {
        let cells = split_row(raw);
        if cells.len() != header.len() {
            issues.push(format!(
                "{INVENTORY_DOC}:{line}: inventory row has {} cells, the header has {}",
                cells.len(),
                header.len()
            ));
            continue;
        }
        rows.push(Row {
            line: *line,
            surface: cells[surface].clone(),
            algorithms: cells[algorithms].clone(),
            implemented: cells[implemented].clone(),
            released: cells[released].clone(),
            deployed: cells[deployed].clone(),
        });
    }
    (rows, issues)
}

/// Classify an inventory cell: `Yes...` is true, `No...` or `Not...` is false.
fn yes_no(cell: &str) -> Option<bool> {
    let lower = cell.to_ascii_lowercase();
    if lower.starts_with("yes") {
        Some(true)
    } else if lower.starts_with("no") {
        Some(false)
    } else {
        None
    }
}

/// True when `token` occurs in `cell` with no ASCII letter or digit directly
/// before or after it.
fn mentions(cell: &str, token: &str) -> bool {
    cell.match_indices(token).any(|(at, _)| {
        let before = cell[..at].chars().next_back();
        let after = cell[at + token.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric())
            && !after.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

fn spellings(name: &str) -> Option<&'static [&'static str]> {
    SPELLINGS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, spelled)| *spelled)
}

fn parse_lock(text: &str) -> BTreeSet<(String, String)> {
    let mut packages = BTreeSet::new();
    let mut name: Option<String> = None;
    for line in text.lines() {
        if let Some(value) = line
            .strip_prefix("name = \"")
            .and_then(|r| r.strip_suffix('"'))
        {
            name = Some(value.to_owned());
        } else if let Some(value) = line
            .strip_prefix("version = \"")
            .and_then(|r| r.strip_suffix('"'))
            && let Some(name) = name.take()
        {
            packages.insert((name, value.to_owned()));
        }
    }
    packages
}

fn read_assets(cbom: &Value) -> (Vec<Asset>, Vec<Library>) {
    let mut assets = Vec::new();
    let mut libraries = Vec::new();
    for component in cbom["components"].as_array().into_iter().flatten() {
        if component["type"] == "library" {
            libraries.push(Library {
                reference: text(component, "bom-ref"),
                name: text(component, "name"),
                version: text(component, "version"),
                purl: text(component, "purl"),
                excluded: component["scope"] == "excluded",
            });
            continue;
        }
        let crypto = &component["cryptoProperties"];
        let mut asset = Asset {
            reference: text(component, "bom-ref"),
            name: text(component, "name"),
            asset_type: text(crypto, "assetType"),
            oid: crypto["oid"].as_str().map(str::to_owned),
            crypto_refs: crypto["protocolProperties"]["cryptoRefArray"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            surfaces: Vec::new(),
            classes: 0,
            statuses: Vec::new(),
        };
        for property in component["properties"].as_array().into_iter().flatten() {
            let value = text(property, "value");
            match property["name"].as_str() {
                Some(SURFACE) => asset.surfaces.push(value),
                Some(CLASS) => asset.classes += 1,
                Some(STATUS) => asset.statuses.push(value),
                _ => {}
            }
        }
        assets.push(asset);
    }
    (assets, libraries)
}

fn check_asset_shape(asset: &Asset, issues: &mut Vec<String>) {
    let at = format!("{CBOM}: {}", asset.reference);
    if asset.surfaces.len() != 1 {
        issues.push(format!("{at}: needs exactly one `{SURFACE}` property"));
    }
    if asset.classes != 1 {
        issues.push(format!("{at}: needs exactly one `{CLASS}` property"));
    }
    let unique: BTreeSet<&String> = asset.statuses.iter().collect();
    if asset.statuses.is_empty() {
        issues.push(format!("{at}: needs at least one `{STATUS}` property"));
    } else if unique.len() != asset.statuses.len() {
        issues.push(format!("{at}: repeats an `{STATUS}` value"));
    }
    if asset.has("designed") && asset.statuses.len() > 1 {
        issues.push(format!(
            "{at}: `designed` means not implemented and cannot be combined with another status"
        ));
    }
    for later in ["tested", "released"] {
        if asset.has(later) && !asset.has("implemented") {
            issues.push(format!("{at}: `{later}` requires `implemented`"));
        }
    }
    if spellings(&asset.name).is_none() {
        issues.push(format!(
            "{at}: no inventory spelling is known for `{}`; add one to SPELLINGS in cbom.rs",
            asset.name
        ));
    }
}

fn check_references(assets: &[Asset], libraries: &[Library], cbom: &Value) -> Vec<String> {
    let mut issues = Vec::new();
    let mut seen = BTreeSet::new();
    for reference in assets
        .iter()
        .map(|a| &a.reference)
        .chain(libraries.iter().map(|l| &l.reference))
    {
        if !seen.insert(reference.as_str()) {
            issues.push(format!("{CBOM}: duplicate bom-ref `{reference}`"));
        }
    }
    let by_ref: BTreeMap<&str, &Asset> = assets.iter().map(|a| (a.reference.as_str(), a)).collect();
    for asset in assets {
        for target in &asset.crypto_refs {
            match by_ref.get(target.as_str()) {
                Some(found)
                    if found.asset_type == "algorithm" && found.surface() == asset.surface() => {}
                _ => issues.push(format!(
                    "{CBOM}: {}: cryptoRefArray entry `{target}` is not an algorithm asset on the same surface",
                    asset.reference
                )),
            }
        }
    }
    let library_refs: BTreeSet<&str> = libraries.iter().map(|l| l.reference.as_str()).collect();
    let mut provided_by = BTreeSet::new();
    for dependency in cbom["dependencies"].as_array().into_iter().flatten() {
        let reference = text(dependency, "ref");
        if !library_refs.contains(reference.as_str()) {
            issues.push(format!(
                "{CBOM}: dependency ref `{reference}` is not a library component"
            ));
        }
        provided_by.insert(reference.clone());
        for target in dependency["provides"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !by_ref.contains_key(target) {
                issues.push(format!(
                    "{CBOM}: `{reference}` provides `{target}`, which is not a cryptographic asset"
                ));
            }
        }
    }
    for library in libraries {
        match (library.excluded, provided_by.contains(&library.reference)) {
            (false, false) => issues.push(format!(
                "{CBOM}: library `{}` has no dependencies entry saying which assets it provides",
                library.reference
            )),
            (true, true) => issues.push(format!(
                "{CBOM}: library `{}` has scope `excluded`, so it cannot provide assets in a dependencies entry",
                library.reference
            )),
            _ => {}
        }
    }
    let mut oids: BTreeMap<&str, BTreeSet<Option<&str>>> = BTreeMap::new();
    for asset in assets {
        oids.entry(asset.name.as_str())
            .or_default()
            .insert(asset.oid.as_deref());
    }
    for (name, found) in oids {
        if found.len() > 1 {
            issues.push(format!(
                "{CBOM}: components named `{name}` disagree on their oid"
            ));
        }
    }
    issues
}

fn check_against_inventory(assets: &[Asset], rows: &[Row]) -> Vec<String> {
    let mut issues = Vec::new();
    let doc_surfaces: BTreeSet<&str> = rows.iter().map(|r| r.surface.as_str()).collect();
    let cbom_surfaces: BTreeSet<&str> = assets.iter().filter_map(Asset::surface).collect();
    for missing in doc_surfaces.difference(&cbom_surfaces) {
        issues.push(format!(
            "{CBOM}: inventory surface `{missing}` in {INVENTORY_DOC} has no CBOM asset"
        ));
    }
    for extra in cbom_surfaces.difference(&doc_surfaces) {
        issues.push(format!(
            "{CBOM}: surface `{extra}` is not a Surface cell of the {INVENTORY_DOC} inventory table"
        ));
    }
    let mut unclassified = BTreeSet::new();
    for row in rows {
        let cells = [
            ("Implemented and tested", &row.implemented),
            ("Released", &row.released),
            ("Deployed", &row.deployed),
        ];
        let mut flags = [false; 3];
        for (index, (column, cell)) in cells.iter().enumerate() {
            match yes_no(cell) {
                Some(flag) => flags[index] = flag,
                None => {
                    unclassified.insert(row.surface.as_str());
                    issues.push(format!(
                        "{INVENTORY_DOC}:{}: `{}` {column} cell must start with Yes, No, or Not",
                        row.line, row.surface
                    ));
                }
            }
        }
        if unclassified.contains(row.surface.as_str()) {
            continue;
        }
        let [implemented, released, deployed] = flags;
        for asset in assets
            .iter()
            .filter(|a| a.surface() == Some(row.surface.as_str()))
        {
            let at = format!("{CBOM}: {} on `{}`", asset.reference, row.surface);
            if let Some(spelled) = spellings(&asset.name) {
                let in_algorithms = spelled.iter().any(|s| mentions(&row.algorithms, s));
                let in_surface = spelled.iter().any(|s| mentions(&row.surface, s));
                let named = in_algorithms || (asset.asset_type != "algorithm" && in_surface);
                if !named {
                    issues.push(format!(
                        "{at}: `{}` is not named in the row's Algorithms cell (accepted spellings: {})",
                        asset.name,
                        spelled.join(", ")
                    ));
                }
            }
            if asset.has("designed") {
                continue;
            }
            for (status, expected, column) in [
                ("released", released, "Released"),
                ("deployed", deployed, "Deployed"),
            ] {
                if asset.has(status) != expected {
                    issues.push(format!(
                        "{at}: status `{status}` is {} but the {column} column says {}",
                        if asset.has(status) { "set" } else { "missing" },
                        if expected { "Yes" } else { "No" }
                    ));
                }
            }
            if asset.has("implemented") != implemented {
                issues.push(format!(
                    "{at}: status `implemented` is {} but the Implemented and tested column says {}",
                    if asset.has("implemented") {
                        "set"
                    } else {
                        "missing"
                    },
                    if implemented { "Yes" } else { "No" }
                ));
            }
        }
    }
    issues
}

fn check_alg_enums(root: &Path, assets: &[Asset]) -> CheckResult<Vec<String>> {
    let mut issues = Vec::new();
    let names_on = |surface: Option<&str>| -> BTreeSet<&str> {
        assets
            .iter()
            .filter(|a| {
                a.asset_type == "algorithm" && surface.is_none_or(|s| a.surface() == Some(s))
            })
            .map(|a| a.name.as_str())
            .collect()
    };
    let mut tied: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for AlgEnum {
        path,
        pointer,
        surface,
    } in ALG_ENUMS
    {
        if let Some(surface) = surface {
            tied.entry(surface).or_default();
        }
        let schema = read_json(&root.join(path))?;
        let values = pointer
            .iter()
            .try_fold(&schema, |value, key| value.get(key))
            .and_then(Value::as_array);
        let Some(values) = values else {
            issues.push(format!("{path}: no `alg` enum at /{}", pointer.join("/")));
            continue;
        };
        let present = names_on(*surface);
        for alg in values.iter().filter_map(Value::as_str) {
            let Some((_, name)) = ALGS.iter().find(|(known, _)| *known == alg) else {
                issues.push(format!(
                    "{path}: alg `{alg}` has no CBOM mapping; add it to ALGS in cbom.rs and an asset to {CBOM}"
                ));
                continue;
            };
            if let Some(surface) = surface {
                tied.entry(surface).or_default().insert(name);
            }
            if !present.contains(name) {
                issues.push(format!(
                    "{CBOM}: alg `{alg}` from {path} needs a `{name}` algorithm asset{}",
                    surface.map(|s| format!(" on `{s}`")).unwrap_or_default()
                ));
            }
        }
    }
    for (surface, allowed) in tied {
        for name in names_on(Some(surface)).difference(&allowed) {
            issues.push(format!(
                "{CBOM}: `{name}` on `{surface}` is not an alg value in that surface's schemas"
            ));
        }
    }
    Ok(issues)
}

fn check_libraries(libraries: &[Library], lock: &BTreeSet<(String, String)>) -> Vec<String> {
    let mut issues = Vec::new();
    let listed: BTreeSet<(String, String)> = libraries
        .iter()
        .map(|l| (l.name.clone(), l.version.clone()))
        .collect();
    for library in libraries {
        let purl = format!("pkg:cargo/{}@{}", library.name, library.version);
        if library.purl != purl || library.reference != purl {
            issues.push(format!(
                "{CBOM}: library `{}` must use `{purl}` as both purl and bom-ref",
                library.name
            ));
        }
        if !lock.contains(&(library.name.clone(), library.version.clone())) {
            issues.push(format!(
                "{CBOM}: library {} {} is not in {LOCK}",
                library.name, library.version
            ));
        }
    }
    for (name, version) in lock {
        if CRYPTO_CRATES.contains(&name.as_str())
            && !listed.contains(&(name.clone(), version.clone()))
        {
            issues.push(format!(
                "{CBOM}: {LOCK} has crypto crate {name} {version}, which the CBOM does not list"
            ));
        }
    }
    issues
}

fn latest_release(doc: &str) -> Option<&str> {
    let start = doc.find(LATEST_RELEASE_PREFIX)? + LATEST_RELEASE_PREFIX.len();
    let rest = &doc[start..];
    rest.find('`').map(|end| &rest[..end])
}

fn check_latest_release(cbom: &Value, doc: &str) -> Vec<String> {
    let recorded = cbom["metadata"]["properties"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == LATEST_RELEASE)
        .and_then(|p| p["value"].as_str());
    match (recorded, latest_release(doc)) {
        (Some(recorded), Some(stated)) if recorded == stated => Vec::new(),
        (recorded, stated) => vec![format!(
            "{CBOM}: `{LATEST_RELEASE}` is {} but {INVENTORY_DOC} says {}",
            recorded.unwrap_or("absent"),
            stated.unwrap_or("nothing")
        )],
    }
}

/// Validate the CBOM against its local profile and keep it in step with the
/// inventory table, the seal algorithm enums, and `Cargo.lock`.
pub fn check_cbom(root: &Path) -> CheckResult<Vec<String>> {
    let cbom = parse_json_no_duplicate_keys(&fs::read(root.join(CBOM))?)?;
    let profile = read_json(&root.join(PROFILE))?;
    let validator = jsonschema::options()
        .should_validate_formats(true)
        .build(&profile)?;
    let shape: Vec<String> = validator
        .iter_errors(&cbom)
        .map(|error| {
            format!(
                "{CBOM}: does not match {PROFILE} at `{}`: {error}",
                error.instance_path()
            )
        })
        .collect();
    if !shape.is_empty() {
        return Ok(shape);
    }
    let doc = fs::read_to_string(root.join(INVENTORY_DOC))?;
    let lock = parse_lock(&fs::read_to_string(root.join(LOCK))?);
    let (rows, mut issues) = parse_inventory(&doc);
    let (assets, libraries) = read_assets(&cbom);
    for asset in &assets {
        check_asset_shape(asset, &mut issues);
    }
    issues.extend(check_references(&assets, &libraries, &cbom));
    issues.extend(check_against_inventory(&assets, &rows));
    issues.extend(check_alg_enums(root, &assets)?);
    issues.extend(check_libraries(&libraries, &lock));
    issues.extend(check_latest_release(&cbom, &doc));
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const DOC: &str = "\
# Post-quantum readiness

The latest published release is `v0.1.4` (2026-12-01).

## Crypto surface inventory

| Surface | Where | Algorithms | Class | Implemented and tested | Released | Deployed | Gap |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Archive seal verification | archive | Ed25519; ML-DSA-65 and RFC 10073 composite; `slh-dsa-sha2-128s` reserved | Mixed | Yes | No; next release | Not applicable | none |
| Time anchors | archive | ML-DSA-44 cosignatures | PQ | Yes | No | Not applicable | none |
| Site TLS | edge | X25519MLKEM768 key exchange | Hybrid | Not applicable | Not applicable | Yes (edge default) | none |

## Next
";

    const LOCK_TEXT: &str = "\
[[package]]
name = \"ed25519-dalek\"
version = \"3.0.0\"

[[package]]
name = \"ml-dsa\"
version = \"0.1.2\"

[[package]]
name = \"serde\"
version = \"1.0.229\"
";

    fn algorithm(
        reference: &str,
        surface: &str,
        name: &str,
        oid: Option<&str>,
        statuses: &[&str],
    ) -> Value {
        let mut crypto = json!({
            "assetType": "algorithm",
            "algorithmProperties": {
                "primitive": "signature",
                "executionEnvironment": "software-plain-ram",
                "implementationPlatform": "generic",
                "cryptoFunctions": ["verify"]
            }
        });
        if let Some(oid) = oid {
            crypto["oid"] = json!(oid);
        }
        let mut properties = vec![
            json!({"name": SURFACE, "value": surface}),
            json!({"name": CLASS, "value": "pq"}),
        ];
        properties.extend(statuses.iter().map(|s| json!({"name": STATUS, "value": s})));
        json!({
            "type": "cryptographic-asset",
            "bom-ref": format!("crypto:{reference}"),
            "name": name,
            "description": "test asset",
            "cryptoProperties": crypto,
            "properties": properties
        })
    }

    fn library(name: &str, version: &str) -> Value {
        let purl = format!("pkg:cargo/{name}@{version}");
        json!({"type": "library", "bom-ref": purl, "name": name, "version": version, "purl": purl})
    }

    fn good_cbom() -> Value {
        let tested = ["implemented", "tested"];
        let mut protocol = algorithm("site-tls", "Site TLS", "TLS", None, &["deployed"]);
        protocol["cryptoProperties"] = json!({
            "assetType": "protocol",
            "protocolProperties": {"type": "tls", "version": "1.3", "cryptoRefArray": ["crypto:site-kex"]}
        });
        json!({
            "bomFormat": "CycloneDX",
            "specVersion": "1.7",
            "serialNumber": "urn:uuid:f8882174-7a34-4a52-8648-0a67dfc88bfd",
            "version": 1,
            "metadata": {
                "timestamp": "2026-12-02T00:00:00Z",
                "component": {"type": "application", "bom-ref": "agentciv", "name": "AgentCiv"},
                "properties": [
                    {"name": "agentciv:inventory", "value": "docs/POST_QUANTUM.md"},
                    {"name": LATEST_RELEASE, "value": "v0.1.4"}
                ]
            },
            "components": [
                algorithm("seal-ed25519", SEAL_SURFACE, "Ed25519", Some("1.3.101.112"), &tested),
                algorithm("seal-ml-dsa-65", SEAL_SURFACE, "ML-DSA-65", None, &tested),
                algorithm("seal-composite", SEAL_SURFACE, "ML-DSA-65-Ed25519-SHA-512", None, &tested),
                algorithm("seal-slh", SEAL_SURFACE, "SLH-DSA-SHA2-128s", None, &["designed"]),
                algorithm("anchor-ml-dsa-44", "Time anchors", "ML-DSA-44", None, &tested),
                algorithm("site-kex", "Site TLS", "X25519MLKEM768", None, &["deployed"]),
                protocol,
                library("ed25519-dalek", "3.0.0"),
                library("ml-dsa", "0.1.2")
            ],
            "dependencies": [
                {"ref": "pkg:cargo/ed25519-dalek@3.0.0", "provides": ["crypto:seal-ed25519", "crypto:seal-composite"]},
                {"ref": "pkg:cargo/ml-dsa@0.1.2", "provides": ["crypto:seal-ml-dsa-65", "crypto:anchor-ml-dsa-44"]}
            ]
        })
    }

    const SEAL_VALUES: &[&str] = &[
        "ed25519",
        "ml-dsa-65",
        "ed25519+ml-dsa-65",
        "slh-dsa-sha2-128s",
    ];
    const POLICY_VALUES: &[&str] = &[
        "ed25519",
        "ml-dsa-44",
        "ml-dsa-65",
        "ed25519+ml-dsa-65",
        "slh-dsa-sha2-128s",
    ];

    /// Default enum values per ALG_ENUMS entry: the seal enum on the seal
    /// surface, the policy weak list anywhere, and empty enums elsewhere.
    fn default_enums() -> Vec<Vec<&'static str>> {
        ALG_ENUMS
            .iter()
            .map(|e| match (e.path, e.pointer[1]) {
                ("schemas/archive-seal.schema.json", _) => SEAL_VALUES.to_vec(),
                ("schemas/archive-seal-policy.schema.json", "weak_algorithms") => {
                    POLICY_VALUES.to_vec()
                }
                _ => Vec::new(),
            })
            .collect()
    }

    fn insert_at(schema: &mut Value, pointer: &[&str], values: &[&str]) {
        let mut node = schema;
        for key in &pointer[..pointer.len() - 1] {
            node = node
                .as_object_mut()
                .unwrap()
                .entry(key.to_string())
                .or_insert_with(|| json!({}));
        }
        node[pointer[pointer.len() - 1]] = json!(values);
    }

    struct Repo {
        cbom: Value,
        doc: String,
        lock: String,
        enums: Vec<Option<Vec<&'static str>>>,
    }

    impl Default for Repo {
        fn default() -> Self {
            Self {
                cbom: good_cbom(),
                doc: DOC.to_owned(),
                lock: LOCK_TEXT.to_owned(),
                enums: default_enums().into_iter().map(Some).collect(),
            }
        }
    }

    impl Repo {
        fn set_enum(&mut self, path: &str, second_key: &str, values: Option<&[&'static str]>) {
            let index = ALG_ENUMS
                .iter()
                .position(|e| e.path == path && e.pointer[1] == second_key)
                .unwrap();
            self.enums[index] = values.map(<[&str]>::to_vec);
        }

        fn write(&self) -> tempfile::TempDir {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            for sub in ["release", "docs", "schemas"] {
                fs::create_dir_all(root.join(sub)).unwrap();
            }
            let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            fs::copy(real.join(PROFILE), root.join(PROFILE)).unwrap();
            fs::write(root.join(CBOM), serde_json::to_vec(&self.cbom).unwrap()).unwrap();
            fs::write(root.join(INVENTORY_DOC), &self.doc).unwrap();
            fs::write(root.join(LOCK), &self.lock).unwrap();
            let mut schemas: BTreeMap<&str, Value> = BTreeMap::new();
            for (entry, values) in ALG_ENUMS.iter().zip(&self.enums) {
                let schema = schemas.entry(entry.path).or_insert_with(|| json!({}));
                if let Some(values) = values {
                    insert_at(schema, entry.pointer, values);
                }
            }
            for (path, schema) in schemas {
                fs::write(root.join(path), serde_json::to_vec(&schema).unwrap()).unwrap();
            }
            dir
        }

        fn issues(&self) -> Vec<String> {
            check_cbom(self.write().path()).unwrap()
        }
    }

    fn component<'a>(cbom: &'a mut Value, reference: &str) -> &'a mut Value {
        cbom["components"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|c| c["bom-ref"] == reference)
            .unwrap()
    }

    fn set_statuses(cbom: &mut Value, reference: &str, statuses: &[&str]) {
        let target = component(cbom, reference);
        let properties = target["properties"].as_array_mut().unwrap();
        properties.retain(|p| p["name"] != STATUS);
        properties.extend(statuses.iter().map(|s| json!({"name": STATUS, "value": s})));
    }

    fn assert_one(issues: &[String], needle: &str) {
        assert!(
            issues.iter().any(|i| i.contains(needle)),
            "expected an issue containing {needle:?}, got {issues:?}"
        );
    }

    #[test]
    fn real_repository_cbom_passes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let issues = check_cbom(&root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn consistent_fixture_passes() {
        assert_eq!(Repo::default().issues(), Vec::<String>::new());
    }

    #[test]
    fn missing_files_and_duplicate_keys_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_cbom(dir.path()).is_err());
        let repo = Repo::default();
        let dir = repo.write();
        fs::write(
            dir.path().join(CBOM),
            br#"{"bomFormat": "CycloneDX", "bomFormat": "CycloneDX"}"#,
        )
        .unwrap();
        assert!(check_cbom(dir.path()).is_err());
        let dir = repo.write();
        fs::remove_file(dir.path().join(ALG_ENUMS[0].path)).unwrap();
        assert!(check_cbom(dir.path()).is_err());
    }

    #[test]
    fn profile_violation_is_reported_alone() {
        let mut repo = Repo::default();
        repo.cbom["specVersion"] = json!("1.6");
        set_statuses(&mut repo.cbom, "crypto:seal-ed25519", &["shipped"]);
        repo.doc = String::new();
        let issues = repo.issues();
        assert!(issues.iter().all(|i| i.contains(PROFILE)), "{issues:?}");
        assert_one(&issues, "/specVersion");
        assert_one(&issues, "at `/components/0`");
    }

    #[test]
    fn surface_sets_must_match() {
        let mut repo = Repo::default();
        repo.doc = repo.doc.replace("| Time anchors |", "| Time stamps |");
        let issues = repo.issues();
        assert_one(&issues, "inventory surface `Time stamps`");
        assert_one(&issues, "surface `Time anchors` is not a Surface cell");
    }

    #[test]
    fn algorithm_must_be_named_in_its_row() {
        let mut repo = Repo::default();
        repo.doc = repo
            .doc
            .replace("ML-DSA-44 cosignatures", "ML-DSA-44x cosignatures");
        assert_one(&repo.issues(), "`ML-DSA-44` is not named");
        let mut repo = Repo::default();
        component(&mut repo.cbom, "crypto:anchor-ml-dsa-44")["name"] = json!("Mystery");
        let issues = repo.issues();
        assert_one(&issues, "no inventory spelling is known for `Mystery`");
    }

    #[test]
    fn protocol_may_be_named_by_its_surface() {
        let mut repo = Repo::default();
        repo.doc = repo.doc.replace("| Site TLS |", "| Site transport |");
        for c in repo.cbom["components"].as_array_mut().unwrap() {
            if let Some(props) = c.get_mut("properties").and_then(Value::as_array_mut) {
                for p in props.iter_mut().filter(|p| p["value"] == "Site TLS") {
                    p["value"] = json!("Site transport");
                }
            }
        }
        assert_one(&repo.issues(), "`TLS` is not named");
    }

    #[test]
    fn released_deployed_and_implemented_follow_the_columns() {
        let mut repo = Repo::default();
        set_statuses(
            &mut repo.cbom,
            "crypto:seal-ed25519",
            &["implemented", "tested", "released"],
        );
        set_statuses(&mut repo.cbom, "crypto:site-kex", &["implemented"]);
        let issues = repo.issues();
        assert_one(
            &issues,
            "status `released` is set but the Released column says No",
        );
        assert_one(
            &issues,
            "status `deployed` is missing but the Deployed column says Yes",
        );
        assert_one(
            &issues,
            "status `implemented` is set but the Implemented and tested column says No",
        );
        let mut repo = Repo::default();
        repo.doc = repo.doc.replace("| PQ | Yes | No |", "| PQ | Yes | Yes |");
        assert_one(
            &repo.issues(),
            "status `released` is missing but the Released column says Yes",
        );
    }

    #[test]
    fn unclassifiable_cells_are_reported() {
        let mut repo = Repo::default();
        repo.doc = repo.doc.replace("| PQ | Yes | No |", "| PQ | Maybe | No |");
        let issues = repo.issues();
        assert_one(
            &issues,
            "Implemented and tested cell must start with Yes, No, or Not",
        );
        assert!(
            !issues.iter().any(|i| i.contains("anchor-ml-dsa-44")),
            "{issues:?}"
        );
    }

    #[test]
    fn status_rules_are_enforced() {
        let mut repo = Repo::default();
        set_statuses(&mut repo.cbom, "crypto:seal-slh", &["designed", "tested"]);
        set_statuses(
            &mut repo.cbom,
            "crypto:seal-ml-dsa-65",
            &["tested", "tested"],
        );
        let issues = repo.issues();
        assert_one(&issues, "`designed` means not implemented");
        assert_one(&issues, "seal-slh: `tested` requires `implemented`");
        assert_one(&issues, "repeats an `agentciv:status` value");
        let mut repo = Repo::default();
        let target = component(&mut repo.cbom, "crypto:seal-composite");
        let props = target["properties"].as_array_mut().unwrap();
        props.push(json!({"name": SURFACE, "value": "Time anchors"}));
        props.retain(|p| p["name"] != CLASS);
        props.push(json!({"name": STATUS, "value": "released"}));
        let issues = repo.issues();
        assert_one(&issues, "needs exactly one `agentciv:surface`");
        assert_one(&issues, "needs exactly one `agentciv:class`");
    }

    #[test]
    fn missing_status_is_reported() {
        let asset = Asset {
            reference: "crypto:x".to_owned(),
            name: "Ed25519".to_owned(),
            asset_type: "algorithm".to_owned(),
            oid: None,
            crypto_refs: Vec::new(),
            surfaces: vec!["S".to_owned()],
            classes: 1,
            statuses: Vec::new(),
        };
        let mut issues = Vec::new();
        check_asset_shape(&asset, &mut issues);
        assert_one(&issues, "needs at least one `agentciv:status`");
    }

    #[test]
    fn references_must_resolve() {
        let mut repo = Repo::default();
        let components = repo.cbom["components"].as_array_mut().unwrap();
        components.push(library("sha2", "0.11.1"));
        components.push(algorithm(
            "seal-ed25519",
            SEAL_SURFACE,
            "Ed25519",
            Some("1.3.101.999"),
            &["implemented", "tested"],
        ));
        component(&mut repo.cbom, "crypto:site-tls")["cryptoProperties"]["protocolProperties"]["cryptoRefArray"] =
            json!(["crypto:seal-ml-dsa-65", "crypto:nowhere"]);
        let deps = repo.cbom["dependencies"].as_array_mut().unwrap();
        deps[0]["provides"] = json!(["crypto:nowhere"]);
        deps.push(json!({"ref": "crypto:seal-ed25519", "provides": ["crypto:seal-ed25519"]}));
        repo.lock
            .push_str("\n[[package]]\nname = \"sha2\"\nversion = \"0.11.1\"\n");
        let issues = repo.issues();
        assert_one(&issues, "duplicate bom-ref `crypto:seal-ed25519`");
        assert_one(&issues, "cryptoRefArray entry `crypto:seal-ml-dsa-65`");
        assert_one(&issues, "cryptoRefArray entry `crypto:nowhere`");
        assert_one(
            &issues,
            "provides `crypto:nowhere`, which is not a cryptographic asset",
        );
        assert_one(
            &issues,
            "dependency ref `crypto:seal-ed25519` is not a library",
        );
        assert_one(
            &issues,
            "library `pkg:cargo/sha2@0.11.1` has no dependencies entry",
        );
        assert_one(&issues, "components named `Ed25519` disagree on their oid");
    }

    #[test]
    fn an_excluded_library_is_listed_without_providing_assets() {
        let mut repo = Repo::default();
        let mut excluded = library("sha2", "0.10.9");
        excluded["scope"] = json!("excluded");
        excluded["description"] =
            json!("Locked only as an optional dependency that no build enables.");
        repo.cbom["components"]
            .as_array_mut()
            .unwrap()
            .push(excluded);
        repo.lock
            .push_str("\n[[package]]\nname = \"sha2\"\nversion = \"0.10.9\"\n");
        let issues = repo.issues();
        assert!(issues.is_empty(), "{issues:?}");

        repo.cbom["dependencies"]
            .as_array_mut()
            .unwrap()
            .push(json!({"ref": "pkg:cargo/sha2@0.10.9", "provides": ["crypto:site-tls"]}));
        let issues = repo.issues();
        assert_one(
            &issues,
            "library `pkg:cargo/sha2@0.10.9` has scope `excluded`, so it cannot provide assets",
        );

        let mut undescribed = Repo::default();
        let mut bare = library("sha2", "0.10.9");
        bare["scope"] = json!("excluded");
        undescribed.cbom["components"]
            .as_array_mut()
            .unwrap()
            .push(bare);
        undescribed
            .lock
            .push_str("\n[[package]]\nname = \"sha2\"\nversion = \"0.10.9\"\n");
        assert!(!undescribed.issues().is_empty());
    }

    #[test]
    fn alg_enums_must_map_to_assets() {
        let mut repo = Repo::default();
        repo.set_enum(
            "schemas/archive-seal.schema.json",
            "alg",
            Some(&["ed25519", "ml-dsa-65", "ed25519+ml-dsa-65", "falcon-512"]),
        );
        repo.set_enum("schemas/archive-seal-renewal.schema.json", "alg", None);
        repo.set_enum(
            "schemas/archive-seal-policy.schema.json",
            "weak_algorithms",
            Some(&["ed25519", "ml-dsa-44", "ml-dsa-87"]),
        );
        let issues = repo.issues();
        assert_one(&issues, "alg `falcon-512` has no CBOM mapping");
        assert_one(&issues, "alg `ml-dsa-87` has no CBOM mapping");
        assert_one(&issues, "archive-seal-renewal.schema.json: no `alg` enum");
        assert_one(
            &issues,
            "`SLH-DSA-SHA2-128s` on `Archive seal verification` is not an alg value",
        );

        let mut repo = Repo::default();
        repo.cbom["components"].as_array_mut().unwrap().retain(|c| {
            c["bom-ref"] != "crypto:seal-slh" && c["bom-ref"] != "crypto:anchor-ml-dsa-44"
        });
        repo.cbom["dependencies"][1]["provides"] = json!(["crypto:seal-ml-dsa-65"]);
        repo.doc = repo.doc.replace(
            "| Time anchors | archive | ML-DSA-44 cosignatures | PQ | Yes | No | Not applicable | none |\n",
            "",
        );
        repo.set_enum(
            "schemas/peer-list.schema.json",
            "signature",
            Some(&["ed25519"]),
        );
        let issues = repo.issues();
        assert_one(
            &issues,
            "alg `slh-dsa-sha2-128s` from schemas/archive-seal.schema.json needs a `SLH-DSA-SHA2-128s` algorithm asset on `Archive seal verification`",
        );
        assert_one(
            &issues,
            "alg `ml-dsa-44` from schemas/archive-seal-policy.schema.json needs a `ML-DSA-44` algorithm asset",
        );
        assert_one(
            &issues,
            "alg `ed25519` from schemas/peer-list.schema.json needs a `Ed25519` algorithm asset on `Signed peer lists (verification)`",
        );
    }

    #[test]
    fn libraries_follow_cargo_lock() {
        let mut repo = Repo::default();
        repo.lock = repo
            .lock
            .replace("version = \"0.1.2\"", "version = \"0.1.3\"");
        repo.lock
            .push_str("\n[[package]]\nname = \"rustls\"\nversion = \"0.23.46\"\n");
        component(&mut repo.cbom, "pkg:cargo/ed25519-dalek@3.0.0")["purl"] =
            json!("pkg:cargo/ed25519-dalek@3.0.1");
        let issues = repo.issues();
        assert_one(&issues, "library ml-dsa 0.1.2 is not in Cargo.lock");
        assert_one(
            &issues,
            "crypto crate ml-dsa 0.1.3, which the CBOM does not list",
        );
        assert_one(&issues, "crypto crate rustls 0.23.46");
        assert_one(
            &issues,
            "`pkg:cargo/ed25519-dalek@3.0.0` as both purl and bom-ref",
        );
        assert!(!issues.iter().any(|i| i.contains("serde")), "{issues:?}");
    }

    #[test]
    fn latest_release_must_match_the_page() {
        let mut repo = Repo::default();
        repo.doc = repo.doc.replace("`v0.1.4`", "`v0.1.5`");
        assert_one(
            &repo.issues(),
            "is v0.1.4 but docs/POST_QUANTUM.md says v0.1.5",
        );
        assert_eq!(
            check_latest_release(&json!({}), "no release sentence"),
            vec![format!(
                "{CBOM}: `{LATEST_RELEASE}` is absent but {INVENTORY_DOC} says nothing"
            )]
        );
    }

    #[test]
    fn inventory_structure_problems_are_reported() {
        let (rows, issues) = parse_inventory("# Title\n");
        assert!(rows.is_empty());
        assert_one(&issues, "missing the `## Crypto surface inventory` heading");
        let (_, issues) = parse_inventory("## Crypto surface inventory\n\n| Surface |\n| --- |\n");
        assert_one(&issues, "needs a header, a separator");
        let (_, issues) = parse_inventory(
            "## Crypto surface inventory\n\n| Surface | Where |\n| --- | --- |\n| a | b |\n",
        );
        assert_one(
            &issues,
            "missing column(s): Algorithms, Implemented and tested, Released, Deployed",
        );
        let mut repo = Repo::default();
        repo.doc = repo
            .doc
            .replace("| Yes (edge default) | none |", "| Yes (edge default) |");
        let issues = repo.issues();
        assert_one(&issues, "inventory row has 7 cells, the header has 8");
        assert_one(&issues, "surface `Site TLS` is not a Surface cell");
    }

    #[test]
    fn helpers_classify_and_match() {
        assert_eq!(yes_no("Yes (host)"), Some(true));
        assert_eq!(yes_no("Not applicable"), Some(false));
        assert_eq!(yes_no("No; later"), Some(false));
        assert_eq!(yes_no("Runner yes"), None);
        assert!(mentions("DHKEM(X25519), AES", "X25519"));
        assert!(!mentions("X25519MLKEM768 only", "X25519"));
        assert!(!mentions("HMAC-SHA256", "SHA256x"));
        assert!(mentions("`hex(SHA-256(alg))`", "SHA-256"));
        let lock = parse_lock("name = \"a\"\nversion = \"1\"\nversion = \"2\"\n");
        assert_eq!(lock.len(), 1);
        assert_eq!(latest_release("The latest published release is `v1"), None);
    }
}
