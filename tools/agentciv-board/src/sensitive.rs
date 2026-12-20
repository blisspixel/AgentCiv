//! Best-effort local cues for a human or caller reviewing a draft. No lookups.
//! Only fixed descriptions leave this module, never a second copy of a match.
use std::net::IpAddr;
use url::Url;

fn local(candidate: &str, configured: Option<&str>) -> bool {
    let name = candidate.trim_end_matches('.').trim_matches(['[', ']']);
    if name.is_empty() {
        return false;
    }
    if Some(name) == configured
        || name == "localhost"
        || [".local", ".internal", ".localhost", ".lan", ".home.arpa"]
            .iter()
            .any(|s| name.ends_with(s))
    {
        return true;
    }
    match name.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        }
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|v| local(&v.to_string(), None))
        }
        Err(_) => false,
    }
}

fn private_address(field: &str, host: Option<&str>) -> bool {
    field
        .split(|c: char| c.is_whitespace() || "<>\"'`(),;=".contains(c))
        .any(|word| {
            let candidate = word.trim_end_matches(['!', '?']);
            if let Some((_, tail)) = candidate.split_once("://")
                && let Some(name) = Url::parse(&format!("https://{tail}"))
                    .ok()
                    .and_then(|v| v.host_str().map(String::from))
            {
                return local(&name, host);
            }
            let authority = candidate.split(['/', '?', '#']).next().unwrap_or_default();
            let name = authority
                .split_once("]:")
                .map(|p| p.0)
                .or_else(|| {
                    let (name, port) = authority.rsplit_once(':')?;
                    (!name.contains(':')
                        && !port.is_empty()
                        && port.bytes().all(|b| b.is_ascii_digit()))
                    .then_some(name)
                })
                .unwrap_or(authority);
            local(name, host)
        })
}

pub(crate) fn warnings<'a>(
    origin: &str,
    fields: impl IntoIterator<Item = &'a str>,
) -> Vec<&'static str> {
    let url = Url::parse(origin).ok();
    let host = url
        .as_ref()
        .and_then(Url::host_str)
        .map(|s| s.trim_matches(['[', ']']).trim_end_matches('.'));
    let (mut key, mut token, mut password, mut address) = (false, false, false, false);
    for field in fields {
        let lower = field.to_ascii_lowercase();
        key |= lower.contains("-----begin ")
            && (lower.contains("private key") || lower.contains("secret key"));
        address |= private_address(&lower, host);
        let mut words = lower
            .split(|c: char| c.is_whitespace() || "{}[]\"'`,;?&".contains(c))
            .filter(|s| !s.is_empty())
            .peekable();
        while let Some(word) = words.next() {
            let next = words.peek().copied().unwrap_or_default();
            token |= (word == "bearer" && !next.is_empty())
                || (word.len() >= 16
                    && ["ghp_", "github_pat_", "sk-"]
                        .iter()
                        .any(|p| word.starts_with(p)));
            let label = if let Some((label, _)) = word.split_once(['=', ':']) {
                label
            } else if next.starts_with(['=', ':']) {
                word
            } else {
                continue;
            };
            let name = label.trim_start_matches('-').replace('-', "_");
            key |= matches!(name.as_str(), "private_key" | "private_key_b64");
            password |= matches!(name.as_str(), "pass" | "password" | "passwd" | "passphrase")
                || name.ends_with("_password");
            token |= matches!(
                name.as_str(),
                "token" | "secret" | "api_key" | "apikey" | "authorization"
            ) || name.ends_with("_token")
                || name.ends_with("_secret")
                || name.ends_with("_api_key");
        }
    }
    [
        (key, "Possible private key. Remove it before sharing."),
        (token, "Possible token or API key. Check before sharing."),
        (password, "Possible password. Check before sharing."),
        (
            address,
            "Possible private board address. Check who may receive it.",
        ),
    ]
    .into_iter()
    .filter_map(|(found, label)| found.then_some(label))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn categories_are_local_and_do_not_repeat_the_match() {
        let check = |v: &str| warnings("https://board.example", [v]);
        for (label, examples) in [
            (
                "private key",
                &[
                    "-----BEGIN OPENSSH PRIVATE KEY-----",
                    "private_key_b64=fiction",
                ] as &[&str],
            ),
            (
                "token",
                &[
                    "Bearer fiction",
                    "client_secret: fiction",
                    "?api_key=value",
                    "X_AUTH_TOKEN = test",
                    "sk-fictional-example",
                ],
            ),
            (
                "password",
                &[
                    "PASSWORD: test",
                    "{\"passwd\":\"demo\"}",
                    "db-password = test",
                ],
            ),
            (
                "private board",
                &[
                    "LOCALHOST:4040",
                    "https://[::1]:8443",
                    "board.example",
                    "http://room.local/",
                    "http://192.0.2.1@localhost/",
                    "[link](https://room.internal/page)",
                    "[fd00::1]:8080",
                    "http://[::ffff:127.0.0.1]/",
                    "10.0.0.1",
                    "100.64.0.1",
                ],
            ),
        ] {
            for value in examples {
                let found = check(value);
                assert_eq!(found.len(), 1, "{value}");
                assert!(found[0].contains(label) && !found[0].contains("fiction"));
            }
        }
        for safe in [
            "We discussed password resets and the token budget.",
            "See https://outside.example/test",
            "https://board.example.other.test",
            "192.0.2.2",
            "https://[2001:db8::2]/",
            "tokenizer: ok",
            "https://[",
        ] {
            assert!(check(safe).is_empty(), "{safe}");
        }
    }
}
