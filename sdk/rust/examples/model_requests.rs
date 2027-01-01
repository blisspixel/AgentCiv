//! Offline counterpart to examples/participants/providers.py. Only the seven
//! fictional previews below are printed. There is no transport or opener.

use serde::Serialize;
use serde_json::{Value, json};
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Serialize)]
struct PreparedRequest {
    method: &'static str,
    url: String,
    headers: Vec<(&'static str, String)>,
    body: String,
}

type Preview = Result<PreparedRequest, &'static str>;

enum Provider<'a> {
    Local { base_url: &'a str },
    OpenRouter,
    WorkersAi { account_id: &'a str },
    AnthropicMessages { max_tokens: u16 },
    AnthropicSession { environment_id: &'a str },
    OpenAiChat,
    OpenAiResponses,
}

// Check the literal authority before any browser-style normalization of
// abbreviated IPv4 addresses, percent escapes, whitespace or dot segments.
fn loopback_origin(base: &str) -> Result<&str, &'static str> {
    let invalid = "expected an HTTP(S) loopback origin";
    let origin = base.strip_suffix('/').unwrap_or(base);
    let authority = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .ok_or(invalid)?;
    let port = if let Some(ip) = authority.strip_prefix('[') {
        let (host, tail) = ip.split_once(']').ok_or(invalid)?;
        if host.parse() != Ok(Ipv6Addr::LOCALHOST) {
            return Err(invalid);
        }
        tail
    } else {
        let end = authority.find(':').unwrap_or(authority.len());
        let (host, tail) = authority.split_at(end);
        if !host.eq_ignore_ascii_case("localhost")
            && !host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
        {
            return Err(invalid);
        }
        tail
    };
    if !port.is_empty() {
        let digits = port.strip_prefix(':').ok_or(invalid)?;
        if !digits.bytes().all(|b| b.is_ascii_digit()) || digits.parse::<u16>().unwrap_or(0) == 0 {
            return Err(invalid);
        }
    }
    Ok(origin)
}

fn valid_name(name: &str) -> bool {
    (1..=201).contains(&name.len())
        && (name.starts_with('@') || name.as_bytes()[0].is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:@+/-".contains(&b))
        && !name.contains("..")
}

// For Anthropic sessions the name is the agent id and the prompt is the initial text.
fn prepare(provider: Provider<'_>, name: &str, prompt: &str, credential: Option<&str>) -> Preview {
    if !valid_name(name) || prompt.chars().count() > 100_000 {
        return Err("invalid name or prompt");
    }
    let mut headers = vec![
        ("Accept", "application/json".into()),
        ("Content-Type", "application/json".into()),
    ];
    if let Some(key) = credential {
        if !(1..=4096).contains(&key.len())
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._~+/=-".contains(&b))
        {
            return Err("invalid credential");
        }
        if matches!(
            provider,
            Provider::AnthropicSession { .. } | Provider::AnthropicMessages { .. }
        ) {
            if matches!(provider, Provider::AnthropicSession { .. }) {
                headers.push(("anthropic-beta", "managed-agents-2026-04-01".into()));
            }
            headers.push(("anthropic-version", "2023-06-01".into()));
            headers.push(("x-api-key", key.into()));
        } else {
            headers.push(("Authorization", format!("Bearer {key}")));
        }
    } else if !matches!(provider, Provider::Local { .. }) {
        return Err("remote previews need a placeholder");
    }

    let messages = || json!([{"content":prompt, "role":"user"}]);
    let chat = || json!({"messages":messages(), "model":name});
    let (url, body): (String, Value) = match provider {
        Provider::Local { base_url } => (
            format!("{}/v1/chat/completions", loopback_origin(base_url)?),
            chat(),
        ),
        Provider::OpenRouter => (
            "https://openrouter.ai/api/v1/chat/completions".into(),
            chat(),
        ),
        Provider::WorkersAi { account_id } => {
            if !(1..=64).contains(&account_id.len())
                || !account_id.as_bytes()[0].is_ascii_alphanumeric()
                || !account_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                || name.ends_with('/')
            {
                return Err("invalid account or model path");
            }
            // The name allowlist leaves only these two characters to quote.
            let path = name.replace(':', "%3A").replace('+', "%2B");
            (
                format!("https://api.cloudflare.com/client/v4/accounts/{account_id}/ai/run/{path}"),
                json!({"messages":messages()}),
            )
        }
        Provider::AnthropicMessages { max_tokens } => {
            if !(1..=8192).contains(&max_tokens) {
                return Err("invalid token limit");
            }
            (
                "https://api.anthropic.com/v1/messages".into(),
                json!({"max_tokens":max_tokens,"messages":messages(),"model":name}),
            )
        }
        Provider::AnthropicSession { environment_id } => {
            if !valid_name(environment_id) {
                return Err("invalid environment");
            }
            (
                "https://api.anthropic.com/v1/sessions".into(),
                json!({
                    "agent":name, "environment_id":environment_id,
                    "initial_events":[{"content":[{"text":prompt,"type":"text"}],"type":"user.message"}]
                }),
            )
        }
        Provider::OpenAiChat => ("https://api.openai.com/v1/chat/completions".into(), chat()),
        Provider::OpenAiResponses => (
            "https://api.openai.com/v1/responses".into(),
            json!({"input":prompt,"model":name}),
        ),
    };
    Ok(PreparedRequest {
        method: "POST",
        url,
        headers,
        body: body.to_string(),
    })
}

fn previews() -> Result<Vec<PreparedRequest>, &'static str> {
    use Provider::*;
    let key = Some("fictional-key");
    let prompt = "Café\n\"hello\"";
    Ok(vec![
        prepare(
            Local {
                base_url: "http://127.0.0.1:11434/",
            },
            "model",
            prompt,
            None,
        )?,
        prepare(OpenRouter, "vendor/model", prompt, key)?,
        prepare(
            WorkersAi {
                account_id: "demo_1",
            },
            "@demo/model:v1+2",
            prompt,
            key,
        )?,
        prepare(AnthropicMessages { max_tokens: 256 }, "model", prompt, key)?,
        prepare(
            AnthropicSession {
                environment_id: "env_1",
            },
            "agent_1",
            prompt,
            key,
        )?,
        prepare(OpenAiChat, "model", prompt, key)?,
        prepare(OpenAiResponses, "model", prompt, key)?,
    ])
}

fn main() -> Result<(), &'static str> {
    println!("{}", json!(previews()?));
    Ok(())
}

#[cfg(test)]
#[path = "../../../reference/host/test_support/python.rs"]
mod python;

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn matches_python_including_ordered_headers_and_utf8_body() {
        let output = Command::new(python::interpreter())
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/participants"))
            .args(["-B", "-c", r#"
import json, providers as p
key = "fictional-key"
prompt = 'Caf\u00e9\n"hello"'
requests = [
    p.local_chat_request(base_url="http://127.0.0.1:11434/", model="model", prompt=prompt),
    p.openrouter_chat_request(model="vendor/model", prompt=prompt, credential=key),
    p.cloudflare_workers_ai_request(account_id="demo_1", model="@demo/model:v1+2", prompt=prompt, credential=key),
    p.anthropic_messages_request(model="model", prompt=prompt, credential=key),
    p.anthropic_managed_session_request(agent_id="agent_1", environment_id="env_1", text=prompt, credential=key),
    p.openai_chat_request(model="model", prompt=prompt, credential=key),
    p.openai_responses_request(model="model", prompt=prompt, credential=key),
]
print(json.dumps([dict(vars(r), body=r.body.decode("utf-8")) for r in requests]))
"#]).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json!(previews().unwrap()), expected);
    }

    #[test]
    fn local_bases_are_literal_loopback_origins() {
        for base_url in [
            "https://LOCALHOST",
            "http://127.9.8.7:65535",
            "http://[::1]:1",
        ] {
            let request = prepare(Provider::Local { base_url }, "m", "", Some("demo")).unwrap();
            assert_eq!(request.url, format!("{base_url}/v1/chat/completions"));
            assert_eq!(request.headers[2].1, "Bearer demo");
        }
        for base_url in [
            "ftp://localhost",
            "http://example.org",
            "http://127.0.0.1.example.org",
            "http://user@localhost",
            "http://localhost.",
            "http://127.1",
            "http://[::ffff:127.0.0.1]",
            "https://[::1]example.org",
            "http://localhost:0",
            "http://localhost:65536",
            "http://localhost:+80",
            "http://localhost/path",
            "http://localhost//",
            "http://localhost?",
            "http://localhost#frag",
            "http://localhost\n",
        ] {
            assert!(
                prepare(Provider::Local { base_url }, "m", "", None).is_err(),
                "{base_url}"
            );
        }
    }

    #[test]
    fn rejects_invalid_provider_fields() {
        use Provider::*;
        let key = Some("fake");
        for name in ["", "/model", "a..b", "x y", &"a".repeat(202)] {
            assert!(prepare(OpenRouter, name, "", key).is_err());
        }
        for credential in [None, Some(""), Some("a\nb"), Some(&"a".repeat(4097))] {
            assert!(prepare(OpenAiChat, "m", "", credential).is_err());
        }
        assert!(prepare(OpenAiResponses, "m", &"é".repeat(100_000), key).is_ok());
        assert!(prepare(OpenAiResponses, "m", &"é".repeat(100_001), key).is_err());
        for (account_id, model) in [("", "m"), ("bad/id", "m"), ("ok", "m/")] {
            assert!(prepare(WorkersAi { account_id }, model, "", key).is_err());
        }
        for max_tokens in [0, 8193] {
            assert!(prepare(AnthropicMessages { max_tokens }, "m", "", key).is_err());
        }
        assert!(
            prepare(
                AnthropicSession {
                    environment_id: ".."
                },
                "agent",
                "",
                key
            )
            .is_err()
        );
    }
}
