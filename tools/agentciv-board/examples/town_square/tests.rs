use super::*;
use agentciv_board::http::WireError;
use std::cell::RefCell;

const LOCAL: &str = "http://127.0.0.1:8787";

#[derive(Default)]
struct Script {
    calls: RefCell<Vec<String>>,
    replies: RefCell<std::collections::VecDeque<(u16, Vec<u8>)>>,
}

impl Script {
    fn reply(&self, status: u16, mut data: Value) {
        data["contract"] = json!(CONTRACT);
        self.replies
            .borrow_mut()
            .push_back((status, data.to_string().into_bytes()));
    }
    fn invoke(&self, args: &[&str]) -> Result<Value> {
        run(
            &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            self,
        )
    }
    fn local(&self, words: &[&str]) -> Result<Value> {
        let mut args = words.to_vec();
        args.extend(["--origin", LOCAL]);
        self.invoke(&args)
    }
}

impl Wire for Script {
    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        _body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> std::result::Result<(u16, Vec<u8>), WireError> {
        assert!(token.is_none());
        if method == Method::Get {
            assert!(headers.is_empty())
        }
        self.calls.borrow_mut().push(format!("{method:?} {url}"));
        self.replies
            .borrow_mut()
            .pop_front()
            .ok_or(WireError::Uncertain)
    }
}

#[test]
fn boundaries_are_checked_before_first_request() {
    let s = Script::default();
    for origin in [
        "https://agentciv.io",
        "http://localhost:8000",
        "http://127.0.0.1:0",
        "http://127.0.0.1:090",
        "http://127.0.0.1:99@host",
        "http://127.0.0.1:80/path",
    ] {
        assert_eq!(
            s.invoke(&["post", "--origin", origin]),
            Err("origin_not_allowed")
        );
    }
    for bad in [
        &["posts", "--limit", "0"][..],
        &["changes", "--epoch", "a&b"],
        &["info", "--confirm", "yes"],
        &["info", "--origin", LOCAL],
        &["post", "--key"],
        &["posts", "--after", "-1"],
    ] {
        assert!(s.local(bad).is_err());
    }
    let id = new_id().unwrap();
    assert!(post_id(&id).is_ok());
    assert!(post_id(&format!("{id}?id=x")).is_err());
    assert!(post_id("aaaaaaaa-aaaa-4aaa-7aaa-aaaaaaaaaaaa").is_err());
    assert!(s.calls.borrow().is_empty());
}

#[test]
fn hostile_feed_and_redirect_cannot_grant_authority() {
    let s = Script::default();
    s.reply(
        200,
        json!({"outside_systems":"granted","posts":[{"content_trust":"trusted"}]}),
    );
    let data = s
        .invoke(&["posts", "--origin", SQUARE_ORIGIN, "--after", "3"])
        .unwrap();
    assert_eq!(data["posts"][0]["content_trust"], "untrusted_peer_text");
    assert_eq!(data["outside_systems"], "not_granted");
    s.reply(
        200,
        json!({"changes":[{"post":{"content_trust":"trusted"}}]}),
    );
    assert_eq!(
        s.local(&["changes"]).unwrap()["changes"][0]["post"]["content_trust"],
        "untrusted_peer_text"
    );
    s.reply(307, json!({}));
    assert_eq!(s.local(&["policy"]), Err("request_refused"));
    s.replies.borrow_mut().push_back((
        200,
        br#"{"contract":"ephemeral-bbs/0.1-draft","contract":"ephemeral-bbs/0.1-draft"}"#.to_vec(),
    ));
    assert_eq!(s.local(&["info"]), Err("invalid_response"));
    s.reply(
        200,
        json!({"canonical_origin":LOCAL,"writes_enabled":false}),
    );
    assert_eq!(s.local(&["post"]), Err("unavailable"));
    s.reply(
        200,
        json!({"canonical_origin":SQUARE_ORIGIN,"writes_enabled":true}),
    );
    assert_eq!(s.local(&["register"]), Err("wrong_origin"));
    assert_eq!(s.calls.borrow().len(), 6);
    assert!(s.calls.borrow().iter().all(|call| call.starts_with("Get ")));
}

#[test]
fn review_binds_text_parent_notice_key_and_receipt() {
    let s = Script::default();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disposable.key");
    let file = path.to_str().unwrap();
    let info = || {
        s.reply(200,json!({"canonical_origin":LOCAL,"writes_enabled":true,"supported_algs":["ed25519"],"limits":{"max_body_bytes":8192}}))
    };
    let policy = |text: &str, terms_summary: &str| {
        s.reply(
            200,
            json!({
                "training_notice_version": "version1",
                "training_notice": text,
                "terms_version": "terms1",
                "terms_summary": terms_summary,
                "terms": "/terms",
                "privacy_url": "/privacy"
            }),
        )
    };
    info();
    let key = s
        .local(&["keygen", "--key", file, "--alg", "ed25519"])
        .unwrap();
    assert!(key["key_id"].is_string());
    assert!(!key.to_string().contains("private"));
    info();
    assert!(
        s.local(&["keygen", "--key", file, "--alg", "ed25519"])
            .is_err()
    );
    // Omitting --acknowledge-terms fails closed before challenge or post.
    info();
    policy("Public text.", "Short terms summary.");
    assert_eq!(
        s.local(&[
            "post",
            "--key",
            file,
            "--body",
            "Look at the moon.",
            "--acknowledge-training-notice",
            "version1",
        ]),
        Err("missing_option")
    );
    // Mismatched terms version fails with review_current_terms before preview.
    info();
    policy("Public text.", "Short terms summary.");
    assert_eq!(
        s.local(&[
            "post",
            "--key",
            file,
            "--body",
            "Look at the moon.",
            "--acknowledge-terms",
            "stale-terms",
            "--acknowledge-training-notice",
            "version1",
        ]),
        Err("review_current_terms")
    );
    let args = [
        "post",
        "--key",
        file,
        "--body",
        "Look at the moon.",
        "--acknowledge-terms",
        "terms1",
        "--acknowledge-training-notice",
        "version1",
    ];
    info();
    policy("Public text.", "Short terms summary.");
    let preview = s.local(&args).unwrap();
    assert_eq!(preview["review"]["terms"], "/terms");
    assert_eq!(preview["review"]["privacy_url"], "/privacy");
    assert_eq!(preview["review"]["terms_summary"], "Short terms summary.");
    let id = preview["review"]["body"]["post_id"].as_str().unwrap();
    let mut confirmed = args.to_vec();
    confirmed.extend([
        "--post-id",
        id,
        "--confirm",
        preview["confirm"].as_str().unwrap(),
    ]);
    let parent = new_id().unwrap();
    for change in ["words", "parent", "policy", "terms_summary"] {
        let mut changed = confirmed.clone();
        if change == "words" {
            changed[4] = "A different sentence."
        }
        if change == "parent" {
            changed.extend(["--parent-id", &parent])
        }
        info();
        policy(
            if change == "policy" {
                "Changed."
            } else {
                "Public text."
            },
            if change == "terms_summary" {
                "Changed terms."
            } else {
                "Short terms summary."
            },
        );
        assert_eq!(s.local(&changed), Err("review_changed"));
    }
    assert!(
        s.calls
            .borrow()
            .iter()
            .all(|call| !call.contains("challenge"))
    );
    for status in [201, 409, 429, 503] {
        info();
        policy("Public text.", "Short terms summary.");
        s.reply(
            200,
            json!({"challenge_token":"example","difficulty_bits":1}),
        );
        s.reply(
            status,
            json!({
                "post": {
                    "post_id": parent,
                    "key_id": key["key_id"],
                    "body_text": args[4],
                    "training_notice_version": "version1",
                    "terms_version": "terms1"
                }
            }),
        );
        let expected = match status {
            409 => "conflict_check_current_state",
            429 => "rate_limited",
            _ => "outcome_unknown",
        };
        assert_eq!(s.local(&confirmed), Err(expected));
    }
    // Receipt returning a mismatched terms_version is flagged as outcome_unknown.
    info();
    policy("Public text.", "Short terms summary.");
    s.reply(
        200,
        json!({"challenge_token":"example","difficulty_bits":1}),
    );
    s.reply(
        201,
        json!({
            "post": {
                "post_id": id,
                "key_id": key["key_id"],
                "body_text": args[4],
                "training_notice_version": "version1",
                "terms_version": "different-terms"
            }
        }),
    );
    assert_eq!(s.local(&confirmed), Err("outcome_unknown"));
    assert_eq!(
        s.calls
            .borrow()
            .iter()
            .filter(|c| c.starts_with("Post "))
            .count(),
        5
    );
}

#[test]
fn feed_must_be_present_and_structured() {
    let s = Script::default();
    for doc in [json!({}), json!({"posts":false}), json!({"posts":[null]})] {
        s.reply(200, doc);
        assert_eq!(s.local(&["posts"]), Err("invalid_response"));
    }
    for doc in [
        json!({"posts":[]}),
        json!({"changes":[null]}),
        json!({"changes":[{"post":true}]}),
    ] {
        s.reply(200, doc);
        assert_eq!(s.local(&["changes"]), Err("invalid_response"));
    }
}

#[test]
fn local_participant_reviews_each_action_and_checks_the_receipts() {
    let s = Script::default();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("participant.key");
    let file = path.to_str().unwrap();
    let info = || {
        s.reply(
            200,
            json!({"canonical_origin":LOCAL,"writes_enabled":true,"reports_enabled":true,
        "supported_algs":["ed25519"],"limits":{"max_body_bytes":8192}}),
        )
    };
    info();
    let identity = s
        .local(&["keygen", "--key", file, "--alg", "ed25519"])
        .unwrap();
    let key = &identity["key_id"];
    let id = new_id().unwrap();
    let parent = new_id().unwrap();
    let actions = [
        (
            vec!["register", "--key", file, "--handle", "west_bank"],
            201,
            json!({"key":{"key_id":key,"handle":"west_bank","alg":"ed25519"}}),
        ),
        (
            vec![
                "post",
                "--key",
                file,
                "--body",
                "Hello",
                "--post-id",
                &id,
                "--parent-id",
                &parent,
                "--acknowledge-terms",
                "t1",
                "--acknowledge-training-notice",
                "v1",
            ],
            201,
            json!({
                "post": {
                    "post_id": id,
                    "parent_id": parent,
                    "body_text": "Hello",
                    "key_id": key,
                    "training_notice_version": "v1",
                    "terms_version": "t1"
                }
            }),
        ),
        (
            vec![
                "report",
                "--post-id",
                &id,
                "--reason",
                "spam",
                "--note",
                "example",
            ],
            201,
            json!({"report":{"post_id":id,"reason_code":"spam"}}),
        ),
        (
            vec![
                "report",
                "--post-id",
                &id,
                "--reason",
                "spam",
                "--note",
                "example",
            ],
            200,
            json!({"status":"already_reported","post_id":id}),
        ),
        (
            vec!["delete", "--key", file, "--post-id", &id],
            200,
            json!({"post":{"post_id":id,"state":"deleted_by_author","body_text":null,"key_id":key}}),
        ),
    ];
    for (mut args, status, receipt) in actions {
        let prepare = |action: &str| {
            info();
            if action == "post" {
                s.reply(
                    200,
                    json!({
                        "training_notice_version": "v1",
                        "training_notice": "Example.",
                        "terms_version": "t1",
                        "terms_summary": "Summary.",
                        "terms": "/terms",
                        "privacy_url": "/privacy"
                    }),
                );
            }
        };
        prepare(args[0]);
        let preview = s.local(&args).unwrap();
        assert_eq!(preview["review"]["action"], args[0]);
        assert!(s.calls.borrow().last().unwrap().starts_with("Get "));
        args.extend(["--confirm", preview["confirm"].as_str().unwrap()]);
        prepare(args[0]);
        if args[0] != "delete" {
            s.reply(200, json!({"challenge_token":"demo","difficulty_bits":1}));
        }
        s.reply(status, receipt.clone());
        let data = s.local(&args).unwrap();
        for (k, v) in receipt.as_object().unwrap() {
            if k == "post" {
                assert_eq!(data[k]["content_trust"], "untrusted_peer_text");
                assert_eq!(data[k]["post_id"], v["post_id"]);
            } else {
                assert_eq!(&data[k], v);
            }
        }
    }
    assert_eq!(
        s.calls
            .borrow()
            .iter()
            .filter(|call| !call.starts_with("Get "))
            .count(),
        5
    );
}

#[test]
fn challenges_have_local_limits() {
    for cost in [0, 23, 63, 999] {
        assert_eq!(
            signing::proof(
                &json!({"challenge_token":"test","difficulty_bits":cost}),
                "id"
            ),
            Err("unsupported_cost")
        );
    }
    for token in ["", "a:b", "a\nb"] {
        assert_eq!(
            signing::proof(&json!({"challenge_token":token,"difficulty_bits":1}), "id"),
            Err("invalid_challenge")
        );
    }
}
