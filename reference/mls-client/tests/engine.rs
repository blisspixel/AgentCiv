//! Engine-level MLS properties without a relay: membership changes, forward secrecy,
//! post-compromise removal, Commit authenticity and ordering, and epoch_authenticator comparison.

use agentciv_mls_client::engine::validate_principal;
use agentciv_mls_client::{ClientError, Incoming, Member, PendingCommit, Suite};
use sha2::{Digest, Sha256};

const GROUP: &str = "room.engine-test";

fn fixture_seed(name: &str) -> [u8; 32] {
    Sha256::digest(format!("agentciv-mls-client test {name}")).into()
}

fn member(name: &str) -> Member {
    Member::new(name, fixture_seed(name)).expect("member")
}

fn flip(bytes: &[u8], index: usize) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out[index] ^= 0x01;
    out
}

/// Creator adds `joiner`; returns the add Commit (already merged by the creator).
fn add(creator: &mut Member, joiner: &mut Member) -> PendingCommit {
    let key_package = joiner.key_package(creator.suite().unwrap()).unwrap();
    let pending = creator
        .add_member(joiner.principal(), &key_package)
        .unwrap();
    creator.confirm_commit().unwrap();
    let (recipient, welcome) = pending.welcome.clone().unwrap();
    assert_eq!(recipient, joiner.principal());
    joiner.join(&welcome).unwrap();
    pending
}

fn commit_of(member: &mut Member, pending: PendingCommit) -> Vec<u8> {
    member.confirm_commit().unwrap();
    pending.commit
}

fn expect_application(result: Result<Incoming, ClientError>) -> (String, Vec<u8>) {
    match result.unwrap() {
        Incoming::Application {
            sender, plaintext, ..
        } => (sender, plaintext),
        other => panic!("expected application message, got {other:?}"),
    }
}

#[test]
fn two_member_round_trip_and_matching_safety_numbers() {
    for suite in Suite::ALL {
        two_member_round_trip_and_matching_safety_numbers_in(suite);
    }
}

fn two_member_round_trip_and_matching_safety_numbers_in(suite: Suite) {
    let mut alice = member("alice");
    let mut bob = member("bob");
    alice.create_group(GROUP, suite).unwrap();
    assert_eq!(alice.epoch().unwrap(), 0);
    let pending = add(&mut alice, &mut bob);
    assert_eq!(pending.from_epoch, 0);
    assert_eq!(alice.epoch().unwrap(), 1);
    assert_eq!(bob.epoch().unwrap(), 1);
    assert_eq!(alice.members().unwrap(), vec!["alice", "bob"]);
    assert_eq!(bob.members().unwrap(), alice.members().unwrap());
    assert_eq!(alice.safety_number().unwrap(), bob.safety_number().unwrap());
    assert!(alice.safety_number().unwrap().starts_with("epoch 1 "));
    assert_eq!(alice.identity().key_id().len(), 64);

    let ciphertext = alice.encrypt(b"hello bob").unwrap();
    assert!(!ciphertext.windows(9).any(|window| window == b"hello bob"));
    let (sender, plaintext) = expect_application(bob.process(&ciphertext));
    assert_eq!(sender, "alice");
    assert_eq!(plaintext, b"hello bob");

    let reply = bob.encrypt(b"hello alice").unwrap();
    let (sender, plaintext) = expect_application(alice.process(&reply));
    assert_eq!(sender, "bob");
    assert_eq!(plaintext, b"hello alice");

    // Replaying an application message is rejected (its generation key is consumed).
    assert!(matches!(
        bob.process(&ciphertext),
        Err(ClientError::Rejected(_))
    ));
}

#[test]
fn five_member_add_update_remove_and_post_removal_secrecy() {
    for suite in Suite::ALL {
        five_member_add_update_remove_and_post_removal_secrecy_in(suite);
    }
}

fn five_member_add_update_remove_and_post_removal_secrecy_in(suite: Suite) {
    let mut alice = member("alice");
    let mut others: Vec<Member> = ["bob", "carol", "dave", "erin"]
        .iter()
        .map(|name| member(name))
        .collect();
    alice.create_group(GROUP, suite).unwrap();
    for index in 0..others.len() {
        let pending = add(&mut alice, &mut others[index]);
        // Existing members apply the add Commit.
        for earlier in others.iter_mut().take(index) {
            assert!(matches!(
                earlier.process(&pending.commit).unwrap(),
                Incoming::Commit {
                    removed_self: false,
                    ..
                }
            ));
        }
    }
    assert_eq!(alice.epoch().unwrap(), 4);
    for other in &others {
        assert_eq!(other.epoch().unwrap(), 4);
        assert_eq!(
            other.safety_number().unwrap(),
            alice.safety_number().unwrap()
        );
    }

    // Carol rotates her keys.
    let pending = others[1].self_update().unwrap();
    let update = commit_of(&mut others[1], pending);
    alice.process(&update).unwrap();
    for (index, other) in others.iter_mut().enumerate() {
        if index != 1 {
            other.process(&update).unwrap();
        }
    }
    assert_eq!(alice.epoch().unwrap(), 5);

    // Alice removes Erin at epoch 5 -> 6. Erin keeps her epoch-5 state.
    let pending = alice.remove_member("erin").unwrap();
    let removal = commit_of(&mut alice, pending);
    for other in others.iter_mut().take(3) {
        other.process(&removal).unwrap();
    }
    let after_removal = alice.encrypt(b"epoch six secret").unwrap();
    for other in others.iter_mut().take(3) {
        let (_, plaintext) = expect_application(other.process(&after_removal));
        assert_eq!(plaintext, b"epoch six secret");
    }
    // Removed member without the removal Commit cannot decrypt epoch E+1.
    let erin = &mut others[3];
    assert!(matches!(
        erin.process(&after_removal),
        Err(ClientError::Rejected(_))
    ));
    // Applying the removal Commit leaves Erin outside the group, still unable to read.
    assert_eq!(
        erin.process(&removal).unwrap(),
        Incoming::Commit {
            epoch: 6,
            removed_self: true
        }
    );
    assert!(!erin.is_active());
    assert_eq!(erin.process(&after_removal), Err(ClientError::NotInGroup));
    assert_eq!(erin.encrypt(b"x"), Err(ClientError::NotInGroup));
    assert_eq!(
        alice.members().unwrap(),
        vec!["alice", "bob", "carol", "dave"]
    );
    assert_eq!(alice.remove_member("erin"), Err(ClientError::UnknownMember));
}

#[test]
fn restored_snapshot_reads_old_traffic_but_lacks_its_own_fresh_update() {
    for suite in Suite::ALL {
        let mut alice = member("alice");
        let mut bob = member("bob");
        alice.create_group(GROUP, suite).unwrap();
        add(&mut alice, &mut bob);
        let mut snapshot = Member::restore(
            "bob",
            fixture_seed("bob"),
            bob.export_state().unwrap(),
            Some(GROUP),
        )
        .unwrap();
        let before = alice.encrypt(b"before the update").unwrap();
        assert_eq!(
            expect_application(snapshot.process(&before)).1,
            b"before the update"
        );

        let pending = bob.self_update().unwrap();
        let update = commit_of(&mut bob, pending);
        alice.process(&update).unwrap();
        let after = alice.encrypt(b"after the update").unwrap();
        assert_eq!(
            expect_application(bob.process(&after)).1,
            b"after the update"
        );

        // Both versions see the Commit. Only the updater generated the new private material.
        assert!(snapshot.process(&update).is_err());
        assert!(snapshot.process(&after).is_err());
    }
}

#[test]
fn late_joiner_cannot_decrypt_earlier_epochs() {
    for suite in Suite::ALL {
        late_joiner_cannot_decrypt_earlier_epochs_in(suite);
    }
}

fn late_joiner_cannot_decrypt_earlier_epochs_in(suite: Suite) {
    let mut alice = member("alice");
    let mut bob = member("bob");
    let mut carol = member("carol");
    alice.create_group(GROUP, suite).unwrap();
    add(&mut alice, &mut bob);
    let before_join = alice.encrypt(b"before carol").unwrap();
    expect_application(bob.process(&before_join));

    let pending = add(&mut alice, &mut carol);
    bob.process(&pending.commit).unwrap();
    assert_eq!(carol.epoch().unwrap(), 2);
    // The epoch-1 message is not decryptable by a member who joined at epoch 2.
    assert!(matches!(
        carol.process(&before_join),
        Err(ClientError::Rejected(_))
    ));
    let after_join = alice.encrypt(b"welcome carol").unwrap();
    assert_eq!(
        expect_application(carol.process(&after_join)).1,
        b"welcome carol"
    );
}

#[test]
fn forged_reordered_and_replayed_commits_are_rejected() {
    for suite in Suite::ALL {
        forged_reordered_and_replayed_commits_are_rejected_in(suite);
    }
}

fn forged_reordered_and_replayed_commits_are_rejected_in(suite: Suite) {
    let mut alice = member("alice");
    let mut bob = member("bob");
    let mut carol = member("carol");
    alice.create_group(GROUP, suite).unwrap();
    add(&mut alice, &mut bob);
    let add_carol = add(&mut alice, &mut carol);
    bob.process(&add_carol.commit).unwrap();

    // Two consecutive Commits by Alice: epoch 2 -> 3 -> 4.
    let first = {
        let pending = alice.self_update().unwrap();
        commit_of(&mut alice, pending)
    };
    let second = {
        let pending = alice.self_update().unwrap();
        commit_of(&mut alice, pending)
    };

    // Forged: one flipped bit anywhere past the header fails decryption or authentication.
    for index in [first.len() / 2, first.len() - 1] {
        assert!(
            matches!(
                bob.process(&flip(&first, index)),
                Err(ClientError::Rejected(_))
            ),
            "byte {index}"
        );
    }
    assert!(matches!(
        bob.process(&first[..first.len() - 8]),
        Err(ClientError::MalformedMessage(_))
    ));
    assert!(matches!(
        bob.process(b"not mls"),
        Err(ClientError::MalformedMessage(_))
    ));

    // Reordered: the epoch-3 -> 4 Commit before the 2 -> 3 Commit is rejected.
    assert!(matches!(
        bob.process(&second),
        Err(ClientError::Rejected(_))
    ));
    assert_eq!(bob.epoch().unwrap(), 2);

    // In order, both apply.
    assert_eq!(
        bob.process(&first).unwrap(),
        Incoming::Commit {
            epoch: 3,
            removed_self: false
        }
    );
    // Replayed: the same Commit again is rejected.
    assert!(matches!(bob.process(&first), Err(ClientError::Rejected(_))));
    bob.process(&second).unwrap();
    assert_eq!(bob.safety_number().unwrap(), alice.safety_number().unwrap());

    // A Commit from a different group (same member names, different keys) is rejected.
    let mut mallory = member("mallory");
    let mut mallory_bob = member("bob-shadow");
    mallory.create_group(GROUP, suite).unwrap();
    add(&mut mallory, &mut mallory_bob);
    let pending = mallory.self_update().unwrap();
    let foreign = commit_of(&mut mallory, pending);
    assert!(matches!(
        bob.process(&foreign),
        Err(ClientError::Rejected(_))
    ));
    assert_eq!(bob.epoch().unwrap(), 4);
}

#[test]
fn split_view_is_detected_by_epoch_authenticator_comparison() {
    for suite in Suite::ALL {
        split_view_is_detected_by_epoch_authenticator_comparison_in(suite);
    }
}

fn split_view_is_detected_by_epoch_authenticator_comparison_in(suite: Suite) {
    let mut alice = member("alice");
    let mut bob = member("bob");
    let mut carol = member("carol");
    let mut dave = member("dave");
    alice.create_group(GROUP, suite).unwrap();
    add(&mut alice, &mut bob);
    let pending = add(&mut alice, &mut carol);
    bob.process(&pending.commit).unwrap();
    let pending = add(&mut alice, &mut dave);
    bob.process(&pending.commit).unwrap();
    carol.process(&pending.commit).unwrap();
    assert_eq!(bob.safety_number().unwrap(), carol.safety_number().unwrap());

    // Alice and Dave each commit at epoch 3. An equivocating relay shows Bob only Alice's
    // Commit and Carol only Dave's. Both reach epoch 4 with different authenticators.
    let alice_fork = alice.self_update().unwrap().commit;
    let dave_fork = dave.self_update().unwrap().commit;
    bob.process(&alice_fork).unwrap();
    carol.process(&dave_fork).unwrap();
    assert_eq!(bob.epoch().unwrap(), 4);
    assert_eq!(carol.epoch().unwrap(), 4);
    assert_ne!(
        bob.epoch_authenticator().unwrap(),
        carol.epoch_authenticator().unwrap()
    );
    assert_ne!(bob.safety_number().unwrap(), carol.safety_number().unwrap());
    // Messages do not cross the fork.
    let from_bob = bob.encrypt(b"fork a").unwrap();
    assert!(matches!(
        carol.process(&from_bob),
        Err(ClientError::Rejected(_))
    ));

    // Discarding a staged Commit keeps the member on its epoch.
    alice.discard_commit().unwrap();
    dave.discard_commit().unwrap();
    assert_eq!(alice.epoch().unwrap(), 3);
}

#[test]
fn key_packages_are_checked_before_mls_processing() {
    for suite in Suite::ALL {
        key_packages_are_checked_before_mls_processing_in(suite);
    }
}

fn key_packages_are_checked_before_mls_processing_in(suite: Suite) {
    let mut alice = member("alice");
    let bob = member("bob");
    alice.create_group(GROUP, suite).unwrap();
    let key_package = bob.key_package(suite).unwrap();
    assert_eq!(
        u16::from_be_bytes([key_package[6], key_package[7]]),
        suite.id()
    );

    // Another suite code point is refused before any key material is decoded.
    let mut other_suite = key_package.clone();
    other_suite[7] = 0x03;
    assert_eq!(
        alice.add_member("bob", &other_suite),
        Err(ClientError::UnsupportedCiphersuite(0x0003))
    );
    let mut wrong_wire = key_package.clone();
    wrong_wire[3] = 0x03;
    assert!(matches!(
        alice.add_member("bob", &wrong_wire),
        Err(ClientError::MalformedMessage(_))
    ));
    assert!(matches!(
        alice.add_member("bob", &key_package[..6]),
        Err(ClientError::MalformedMessage(_))
    ));
    assert!(matches!(
        alice.add_member("bob", &key_package[..key_package.len() - 1]),
        Err(ClientError::MalformedMessage(_))
    ));
    // A tampered signature fails validation.
    let tampered = flip(&key_package, key_package.len() - 1);
    assert!(matches!(
        alice.add_member("bob", &tampered),
        Err(ClientError::InvalidKeyPackage(_))
    ));
    // A relay that substitutes another principal's KeyPackage is caught.
    assert_eq!(
        alice.add_member("carol", &key_package),
        Err(ClientError::KeyPackageIdentityMismatch)
    );
    assert_eq!(alice.epoch().unwrap(), 0);
}

#[test]
fn welcome_and_state_errors_are_typed() {
    for suite in Suite::ALL {
        welcome_and_state_errors_are_typed_in(suite);
    }
}

fn welcome_and_state_errors_are_typed_in(suite: Suite) {
    let mut alice = member("alice");
    let mut bob = member("bob");
    let mut carol = member("carol");
    assert_eq!(alice.epoch(), Err(ClientError::NotInGroup));
    assert_eq!(alice.encrypt(b"x"), Err(ClientError::NotInGroup));
    assert_eq!(alice.self_update(), Err(ClientError::NotInGroup));
    assert_eq!(alice.confirm_commit(), Err(ClientError::NotInGroup));
    let mut outsider = member("outsider");
    outsider.create_group("room.other", suite).unwrap();
    let foreign = outsider.encrypt(b"x").unwrap();
    assert_eq!(alice.process(&foreign), Err(ClientError::NotInGroup));
    alice.create_group(GROUP, suite).unwrap();
    assert_eq!(
        alice.create_group(GROUP, suite),
        Err(ClientError::AlreadyInGroup)
    );

    let key_package = bob.key_package(suite).unwrap();
    let pending = alice.add_member("bob", &key_package).unwrap();
    alice.confirm_commit().unwrap();
    let welcome = pending.welcome.unwrap().1;
    // A Welcome for Bob is useless to Carol.
    assert!(matches!(
        carol.join(&welcome),
        Err(ClientError::WelcomeRejected(_))
    ));
    assert!(matches!(
        carol.join(&key_package),
        Err(ClientError::MalformedMessage(_))
    ));
    assert!(matches!(
        carol.join(b"junk"),
        Err(ClientError::MalformedMessage(_))
    ));
    bob.join(&welcome).unwrap();
    assert_eq!(bob.join(&welcome), Err(ClientError::AlreadyInGroup));
    // A KeyPackage is not group traffic.
    assert!(matches!(
        bob.process(&key_package),
        Err(ClientError::MalformedMessage(_))
    ));

    assert_eq!(
        Member::new("", [0; 32]).err(),
        Some(ClientError::InvalidPrincipal)
    );
    assert_eq!(
        Member::new("has space", [0; 32]).err(),
        Some(ClientError::InvalidPrincipal)
    );
    assert!(validate_principal(&"a".repeat(128)).is_ok());
    assert_eq!(
        validate_principal(&"a".repeat(129)),
        Err(ClientError::InvalidPrincipal)
    );
}

#[test]
fn error_codes_and_display_are_stable() {
    let cases: Vec<(ClientError, &str, &str)> = vec![
        (
            ClientError::InvalidPrincipal,
            "invalid_principal",
            "invalid_principal",
        ),
        (
            ClientError::MalformedMessage("m".into()),
            "malformed_message",
            "malformed_message: m",
        ),
        (
            ClientError::UnsupportedCiphersuite(0xff),
            "unsupported_ciphersuite",
            "unsupported_ciphersuite: 0x00ff",
        ),
        (
            ClientError::CiphersuiteMismatch {
                group: 0x0010,
                key_package: 0x0001,
            },
            "ciphersuite_mismatch",
            "ciphersuite_mismatch: group 0x0010, key package 0x0001",
        ),
        (
            ClientError::InvalidKeyPackage("k".into()),
            "invalid_key_package",
            "invalid_key_package: k",
        ),
        (
            ClientError::KeyPackageIdentityMismatch,
            "key_package_identity_mismatch",
            "key_package_identity_mismatch",
        ),
        (ClientError::NotInGroup, "not_in_group", "not_in_group"),
        (
            ClientError::AlreadyInGroup,
            "already_in_group",
            "already_in_group",
        ),
        (
            ClientError::UnknownMember,
            "unknown_member",
            "unknown_member",
        ),
        (
            ClientError::Rejected("r".into()),
            "message_rejected",
            "message_rejected: r",
        ),
        (
            ClientError::WelcomeRejected("w".into()),
            "welcome_rejected",
            "welcome_rejected: w",
        ),
        (
            ClientError::State("s".into()),
            "state_error",
            "state_error: s",
        ),
        (
            ClientError::Relay {
                status: Some(409),
                code: "epoch_conflict".into(),
            },
            "epoch_conflict",
            "relay 409: epoch_conflict",
        ),
        (
            ClientError::Relay {
                status: None,
                code: "relay_unreachable".into(),
            },
            "relay_unreachable",
            "relay: relay_unreachable",
        ),
        (
            ClientError::EpochMismatch { local: 1, relay: 2 },
            "epoch_mismatch",
            "epoch_mismatch: local 1, relay 2",
        ),
    ];
    for (error, code, display) in cases {
        assert_eq!(error.code(), code);
        assert_eq!(error.to_string(), display);
    }
}
