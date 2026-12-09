//! Cross-implementation RFC 9420 differential interoperability tests on suite `0x0001`
//! (`MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519`), pairing this crate's `openmls`-backed
//! [`Member`] with AWS Labs `mls-rs` (`mls-rs-crypto-rustcrypto`) over raw serialized RFC 9420
//! wire bytes.
//!
//! Scope honesty: this verifies RFC 9420 classical suite `0x0001` wire parity between two
//! independent Rust MLS implementations in local tests. It does NOT cover the provisional
//! post-quantum suites (`0x004F` and `0x0051`) and is not an external deployment result.

use agentciv_mls_client::{Incoming, Member, Suite};
use mls_rs::client_builder::MlsConfig;
use mls_rs::group::ReceivedMessage;
use mls_rs::identity::basic::{BasicCredential, BasicIdentityProvider};
use mls_rs::mls_rules::{CommitOptions, DefaultMlsRules, EncryptionOptions};
use mls_rs::{CipherSuite, CipherSuiteProvider, Client, CryptoProvider, ExtensionList, MlsMessage};
use mls_rs_crypto_rustcrypto::RustCryptoProvider;
use sha2::{Digest, Sha256};

fn openmls_member(principal: &str) -> Member {
    let seed: [u8; 32] = Sha256::digest(format!("differential-openmls-{principal}")).into();
    Member::new(principal, seed).expect("openmls member")
}

fn mls_rs_client(principal: &str) -> Client<impl MlsConfig> {
    let crypto = RustCryptoProvider::default();
    let cs = crypto
        .cipher_suite_provider(CipherSuite::CURVE25519_AES128)
        .expect("suite 0x0001");
    let (secret_key, public_key) = cs.signature_key_generate().expect("sig key");
    let signing_identity = mls_rs::identity::SigningIdentity::new(
        BasicCredential::new(principal.as_bytes().to_vec()).into_credential(),
        public_key,
    );
    let rules = DefaultMlsRules::new()
        .with_commit_options(
            CommitOptions::new()
                .with_ratchet_tree_extension(true)
                .with_single_welcome_message(true),
        )
        .with_encryption_options(EncryptionOptions::new(true, Default::default()));
    Client::builder()
        .identity_provider(BasicIdentityProvider::new())
        .crypto_provider(crypto)
        .mls_rules(rules)
        .signing_identity(signing_identity, secret_key, CipherSuite::CURVE25519_AES128)
        .build()
}

#[test]
fn openmls_creator_and_mls_rs_joiner_interoperate_on_suite_0x0001() {
    let mut alice = openmls_member("alice");
    let bob = mls_rs_client("bob");

    alice
        .create_group("room.diff.a", Suite::Classical)
        .expect("openmls create_group");

    // Bob (mls-rs) builds an RFC 9420 KeyPackage and serializes it to raw wire bytes.
    let bob_kp_bytes = bob
        .generate_key_package_message(ExtensionList::default(), ExtensionList::default(), None)
        .expect("mls-rs kp")
        .to_bytes()
        .expect("kp bytes");

    // Alice (openmls) validates and adds Bob, producing Commit + Welcome wire bytes.
    let pending = alice
        .add_member("bob", &bob_kp_bytes)
        .expect("openmls add_member");
    let (_, welcome_bytes) = pending.welcome.expect("welcome");
    let epoch = alice.confirm_commit().expect("confirm commit");
    assert_eq!(epoch, 1);

    // Bob (mls-rs) joins from Alice's raw RFC 9420 Welcome bytes.
    let welcome_msg = MlsMessage::from_bytes(&welcome_bytes).expect("parse welcome");
    let (mut bob_group, _) = bob
        .join_group(None, &welcome_msg, None)
        .expect("mls-rs join_group");
    assert_eq!(bob_group.current_epoch(), 1);

    // Both independent RFC 9420 implementations MUST derive the exact same epoch_authenticator.
    assert_eq!(
        alice.epoch_authenticator().expect("openmls auth"),
        bob_group
            .epoch_authenticator()
            .expect("mls-rs auth")
            .to_vec()
    );

    // Alice (openmls) -> Bob (mls-rs) encrypted PrivateMessage.
    let ct_a = alice
        .encrypt(b"hello from openmls")
        .expect("openmls encrypt");
    let msg_a = MlsMessage::from_bytes(&ct_a).expect("parse app msg");
    let received_a = bob_group
        .process_incoming_message(msg_a)
        .expect("mls-rs decrypt");
    match received_a {
        ReceivedMessage::ApplicationMessage(app) => {
            assert_eq!(app.data(), b"hello from openmls");
        }
        other => panic!("expected application message, got {other:?}"),
    }

    // Bob (mls-rs) -> Alice (openmls) encrypted PrivateMessage.
    let ct_b = bob_group
        .encrypt_application_message(b"hello from mls-rs", Vec::new())
        .expect("mls-rs encrypt")
        .to_bytes()
        .expect("ct bytes");
    assert_eq!(
        alice.process(&ct_b).expect("openmls decrypt"),
        Incoming::Application {
            sender: "bob".to_owned(),
            epoch: 1,
            plaintext: b"hello from mls-rs".to_vec(),
        }
    );

    // Bob (mls-rs) commits a key update to epoch 2; Alice (openmls) merges it and authenticators match.
    let commit_out = bob_group.commit(Vec::new()).expect("mls-rs commit");
    bob_group.apply_pending_commit().expect("apply pending");
    let commit_bytes = commit_out.commit_message.to_bytes().expect("commit bytes");
    assert_eq!(
        alice.process(&commit_bytes).expect("openmls merge commit"),
        Incoming::Commit {
            epoch: 2,
            removed_self: false,
        }
    );
    assert_eq!(
        alice.epoch_authenticator().expect("openmls auth e2"),
        bob_group
            .epoch_authenticator()
            .expect("mls-rs auth e2")
            .to_vec()
    );
}

#[test]
fn mls_rs_creator_and_openmls_joiner_interoperate_on_suite_0x0001() {
    let alice = mls_rs_client("alice");
    let mut bob = openmls_member("bob");

    let mut alice_group = alice
        .create_group_with_id(
            b"room.diff.b".to_vec(),
            ExtensionList::default(),
            ExtensionList::default(),
            None,
        )
        .expect("mls-rs create_group");

    // Bob (openmls) publishes a suite 0x0001 KeyPackage as raw RFC 9420 wire bytes.
    let bob_kp_bytes = bob
        .key_package(Suite::Classical)
        .expect("openmls key_package");
    let bob_kp_msg = MlsMessage::from_bytes(&bob_kp_bytes).expect("mls-rs parse kp");

    // Alice (mls-rs) adds Bob and applies her Commit.
    let commit_out = alice_group
        .commit_builder()
        .add_member(bob_kp_msg)
        .expect("add member")
        .build()
        .expect("build commit");
    alice_group.apply_pending_commit().expect("apply");
    let welcome_bytes = commit_out
        .welcome_messages
        .first()
        .expect("welcome")
        .to_bytes()
        .expect("welcome bytes");

    // Bob (openmls) joins from mls-rs's Welcome.
    let epoch = bob.join(&welcome_bytes).expect("openmls join");
    assert_eq!(epoch, 1);
    assert_eq!(bob.group_id().as_deref(), Some("room.diff.b"));

    // Epoch authenticators MUST match across both libraries.
    assert_eq!(
        bob.epoch_authenticator().expect("openmls auth"),
        alice_group
            .epoch_authenticator()
            .expect("mls-rs auth")
            .to_vec()
    );

    // Bidirectional encrypted application messages.
    let ct_a = alice_group
        .encrypt_application_message(b"from mls-rs creator", Vec::new())
        .expect("mls-rs encrypt")
        .to_bytes()
        .expect("bytes");
    assert_eq!(
        bob.process(&ct_a).expect("openmls decrypt"),
        Incoming::Application {
            sender: "alice".to_owned(),
            epoch: 1,
            plaintext: b"from mls-rs creator".to_vec(),
        }
    );

    let ct_b = bob
        .encrypt(b"reply from openmls joiner")
        .expect("openmls encrypt");
    let msg_b = MlsMessage::from_bytes(&ct_b).expect("parse");
    match alice_group
        .process_incoming_message(msg_b)
        .expect("mls-rs decrypt")
    {
        ReceivedMessage::ApplicationMessage(app) => {
            assert_eq!(app.data(), b"reply from openmls joiner");
        }
        other => panic!("expected application message, got {other:?}"),
    }

    // Bob (openmls) commits a self-update to epoch 2; Alice (mls-rs) merges it cleanly.
    let staged = bob.self_update().expect("openmls self_update");
    assert_eq!(bob.confirm_commit().expect("confirm"), 2);
    let commit_msg = MlsMessage::from_bytes(&staged.commit).expect("parse commit");
    alice_group
        .process_incoming_message(commit_msg)
        .expect("mls-rs merge");
    assert_eq!(alice_group.current_epoch(), 2);
    assert_eq!(
        bob.epoch_authenticator().expect("openmls auth e2"),
        alice_group
            .epoch_authenticator()
            .expect("mls-rs auth e2")
            .to_vec()
    );
}
