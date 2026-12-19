//! The client file: trusted private input written by the operator or the local room tools.

use crate::text::clean_line;
use crate::{BoardError, refuse};
use agentciv_archive::issue::SealKey;
use agentciv_archive::parse_unique;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use url::Url;

pub const MAX_CLIENT_BYTES: usize = 65_536;

#[derive(Clone, Debug, Default)]
pub struct ClientFile {
    /// Canonical origin: scheme, host and non-default port, no trailing slash.
    pub origin: String,
    pub world: String,
    pub principal: String,
    /// The bearer token, or empty when the file names a key file instead.
    pub token: String,
    /// The roster, own principal included, in file order. Empty when the file has none.
    pub members: Vec<String>,
    /// A key file to sign requests with in place of the token, as written in the file.
    pub key_file: Option<PathBuf>,
    /// The `not_after` the operator registered for that key, in Unix seconds, if stated.
    pub key_not_after: Option<i64>,
    /// The key itself, read by [`load_client`]. Its private half is never printed.
    pub signing_key: Option<Arc<SealKey>>,
}

impl ClientFile {
    /// True when the file lists at least one member besides the visitor.
    pub fn roster_known(&self) -> bool {
        self.members.iter().any(|member| member != &self.principal)
    }
}

/// A loopback IP literal: `127.0.0.0/8` or `::1`. The name `localhost` is not accepted,
/// because a resolver or a hosts file could point it elsewhere and plain `http` would then
/// carry the credential off the machine.
pub fn loopback(host: &str) -> bool {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<std::net::IpAddr>()
        .is_ok_and(|address| address.is_loopback())
}

/// Parse an origin or endpoint URL. `https` anywhere, plain `http` only for a loopback IP
/// literal. No user information and no fragment.
pub fn checked_url(input: &str) -> Option<Url> {
    if input.len() > 8192 {
        return None;
    }
    let url = Url::parse(input).ok()?;
    let host = url.host_str()?;
    let scheme_ok = match url.scheme() {
        "https" => true,
        "http" => loopback(host),
        _ => false,
    };
    (scheme_ok && url.username().is_empty() && url.password().is_none() && url.fragment().is_none())
        .then_some(url)
}

/// True when `url` is acceptable and shares scheme, host and port with `origin`.
pub fn same_origin(origin: &str, url: &str) -> bool {
    match (checked_url(origin), checked_url(url)) {
        (Some(left), Some(right)) => left.origin() == right.origin(),
        _ => false,
    }
}

pub fn parse_client(input: &str) -> Result<ClientFile, BoardError> {
    let invalid = |detail: &str| {
        refuse(
            "invalid_client_file",
            format!("The client file is not usable: {detail}. Nothing was sent."),
        )
    };
    if input.len() > MAX_CLIENT_BYTES {
        return Err(invalid("it is too large"));
    }
    let value = parse_unique(input).map_err(|_| invalid("it is not one JSON object"))?;
    let text = |key: &str, maximum: usize| -> Result<String, BoardError> {
        value[key]
            .as_str()
            .filter(|item| clean_line(item, maximum))
            .map(str::to_owned)
            .ok_or_else(|| invalid(&format!("`{key}` is missing or not a plain line")))
    };
    let origin_text = text("origin", 2048)?;
    let url = checked_url(&origin_text).ok_or_else(|| {
        invalid("`origin` must be https, or http on a loopback address, with no user information")
    })?;
    if url.path() != "/" || url.query().is_some() {
        return Err(invalid("`origin` must not carry a path or a query"));
    }
    let world = text("world", 1024)?;
    let principal = text("principal", 1024)?;
    // One credential, never both: a token, or a key file that signs every request.
    let (token, key_file) = match (&value["token"], &value["key_file"]) {
        (serde_json::Value::Null, serde_json::Value::Null) => {
            return Err(invalid("it names neither `token` nor `key_file`"));
        }
        (serde_json::Value::Null, _) => {
            (String::new(), Some(PathBuf::from(text("key_file", 4096)?)))
        }
        (_, serde_json::Value::Null) => (text("token", 4096)?, None),
        _ => {
            return Err(invalid(
                "it names both `token` and `key_file`; a client uses one credential, never both",
            ));
        }
    };
    if token.chars().any(char::is_whitespace) {
        return Err(invalid("`token` holds white space"));
    }
    let key_not_after = match &value["key_not_after"] {
        serde_json::Value::Null => None,
        _ if key_file.is_none() => {
            return Err(invalid("`key_not_after` is set without a `key_file`"));
        }
        stated => Some(
            stated
                .as_str()
                .and_then(crate::signing::parse_not_after)
                .ok_or_else(|| invalid("`key_not_after` is not YYYY-MM-DDTHH:MM:SSZ"))?,
        ),
    };
    let mut members = Vec::new();
    match &value["members"] {
        serde_json::Value::Null => {}
        serde_json::Value::Array(items) => {
            for item in items {
                let member = item
                    .as_str()
                    .filter(|member| clean_line(member, 1024))
                    .ok_or_else(|| invalid("`members` holds an entry that is not a plain line"))?;
                if !members.iter().any(|known| known == member) {
                    members.push(member.to_owned());
                }
            }
        }
        _ => return Err(invalid("`members` is not a list")),
    }
    Ok(ClientFile {
        origin: url.origin().ascii_serialization(),
        world,
        principal,
        token,
        members,
        key_file,
        key_not_after,
        signing_key: None,
    })
}

pub fn load_client(path: &Path) -> Result<ClientFile, BoardError> {
    let unreadable = || {
        refuse(
            "client_file_unavailable",
            "The client file could not be read. Nothing was sent.",
        )
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| unreadable())?
        .take((MAX_CLIENT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| unreadable())?;
    let input = String::from_utf8(bytes).map_err(|_| unreadable())?;
    let mut client = parse_client(&input)?;
    if let Some(key_file) = &client.key_file {
        // A relative key file is read from the client file's own folder.
        let path = match path.parent() {
            Some(folder) if key_file.is_relative() => folder.join(key_file),
            _ => key_file.clone(),
        };
        client.signing_key = Some(Arc::new(crate::signing::load_key(&path)?));
    }
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(origin: &str) -> String {
        serde_json::json!({"origin": origin, "world": "civ:x", "principal": "agent:a",
            "token": "tok", "members": ["agent:a", "agent:b", "agent:b"], "extra": 1})
        .to_string()
    }

    #[test]
    fn origins_are_https_or_loopback_http_and_canonical() {
        let client = parse_client(&file("https://Board.Example:443/")).unwrap();
        assert_eq!(client.origin, "https://board.example");
        assert_eq!(client.members, ["agent:a", "agent:b"]);
        assert!(client.roster_known());
        assert!(parse_client(&file("http://127.0.0.1:8787")).is_ok());
        assert!(parse_client(&file("http://[::1]:8787")).is_ok());
        assert!(parse_client(&file("http://127.8.9.10:8787")).is_ok());
        for bad in [
            "http://localhost:8787",
            "http://LOCALHOST",
            "http://localhost.:8787",
            "http://128.0.0.1",
            "http://[::2]",
            "http://board.example",
            "ftp://127.0.0.1",
            "https://user@board.example",
            "https://board.example/path",
            "https://board.example/?q=1",
            "not a url",
        ] {
            assert_eq!(
                parse_client(&file(bad)).unwrap_err().code,
                "invalid_client_file",
                "{bad}"
            );
        }
    }

    #[test]
    fn required_fields_and_roster_shape_are_checked() {
        for broken in [
            r#"{"origin":"https://b.example","world":"w","principal":"p"}"#,
            r#"{"origin":"https://b.example","world":"w","principal":"p","token":"a b"}"#,
            r#"{"origin":"https://b.example","world":"w\u001b","principal":"p","token":"t"}"#,
            r#"{"origin":"https://b.example","world":"w","principal":"p","token":"t","members":"x"}"#,
            r#"{"origin":"https://b.example","world":"w","principal":"p","token":"t","members":[1]}"#,
            r#"[1]"#,
            r#"{"origin":"a","origin":"b"}"#,
        ] {
            assert_eq!(
                parse_client(broken).unwrap_err().code,
                "invalid_client_file",
                "{broken}"
            );
        }
        let alone = parse_client(
            r#"{"origin":"https://b.example","world":"w","principal":"p","token":"t","members":["p"]}"#,
        )
        .unwrap();
        assert!(!alone.roster_known());
        assert_eq!(
            parse_client(&" ".repeat(MAX_CLIENT_BYTES + 1))
                .unwrap_err()
                .code,
            "invalid_client_file"
        );
        assert_eq!(
            load_client(Path::new("/nonexistent/agentciv-board/client.json"))
                .unwrap_err()
                .code,
            "client_file_unavailable"
        );
    }

    #[test]
    fn a_client_file_holds_a_token_or_a_key_file_never_both() {
        let base = |extra: serde_json::Value| {
            let mut file = serde_json::json!({"origin": "https://b.example", "world": "w",
                "principal": "p"});
            for (key, value) in extra.as_object().unwrap() {
                file[key] = value.clone();
            }
            parse_client(&file.to_string())
        };
        let keyed = base(serde_json::json!({"key_file": "k.json",
            "key_not_after": "2027-01-01T00:00:00Z"}))
        .unwrap();
        assert_eq!(keyed.token, "");
        assert_eq!(keyed.key_file.as_deref(), Some(Path::new("k.json")));
        assert_eq!(keyed.key_not_after, Some(1_798_761_600));
        assert!(keyed.signing_key.is_none(), "parsing reads no key file");
        for (extra, detail) in [
            (serde_json::json!({}), "neither"),
            (
                serde_json::json!({"token": "t", "key_file": "k.json"}),
                "both",
            ),
            (
                serde_json::json!({"token": "t", "key_not_after": "2027-01-01T00:00:00Z"}),
                "without",
            ),
            (
                serde_json::json!({"key_file": "k.json", "key_not_after": "soon"}),
                "YYYY",
            ),
            (
                serde_json::json!({"key_file": "k.json", "key_not_after": 5}),
                "YYYY",
            ),
            (serde_json::json!({"key_file": 5}), "key_file"),
        ] {
            let error = base(extra.clone()).unwrap_err();
            assert_eq!(error.code, "invalid_client_file");
            assert!(error.message.contains(detail), "{extra}: {}", error.message);
        }
    }

    #[test]
    fn a_relative_key_file_is_read_from_the_client_files_folder() {
        let directory = tempfile::TempDir::new().unwrap();
        crate::signing::new_key(&directory.path().join("k.json"), Some("ed25519"), 0).unwrap();
        let path = directory.path().join("client.json");
        std::fs::write(
            &path,
            r#"{"origin":"https://b.example","world":"w","principal":"p","key_file":"k.json"}"#,
        )
        .unwrap();
        let client = load_client(&path).unwrap();
        assert_eq!(client.signing_key.unwrap().alg().as_str(), "ed25519");
        std::fs::write(
            &path,
            r#"{"origin":"https://b.example","world":"w","principal":"p","key_file":"no.json"}"#,
        )
        .unwrap();
        assert_eq!(load_client(&path).unwrap_err().code, "key_file_unreadable");
    }

    #[test]
    fn same_origin_compares_scheme_host_and_port() {
        assert!(same_origin("https://b.example", "https://b.example/events"));
        assert!(!same_origin(
            "https://b.example",
            "https://b.example:8443/events"
        ));
        assert!(!same_origin(
            "https://b.example",
            "https://c.example/events"
        ));
        assert!(!same_origin("https://b.example", "http://b.example/events"));
        assert!(!same_origin(
            "https://b.example",
            "https://b.example/events#x"
        ));
    }
}
