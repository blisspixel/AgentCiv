//! Decision Gate 1 and Decision Gate 2 verification suite for `agentciv-room` (#492).

use std::process::Command;

use agentciv_room::{
    ExportMode, ExportScope, ObjectScope, OperationRequest, PrimitiveKind, RenderFormat, RoomError,
    RoomOperation, RoomState, RoomStore, ThemeId, compare_thread_vs_room,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::tempdir;

fn file_sha256(path: &std::path::Path) -> Vec<u8> {
    let bytes = std::fs::read(path).expect("read state file");
    Sha256::digest(&bytes).to_vec()
}

fn req(
    op_id: &str,
    principal: &str,
    scene_ver: Option<u64>,
    operation: RoomOperation,
) -> OperationRequest {
    OperationRequest {
        op_id: op_id.to_owned(),
        principal: principal.to_owned(),
        expected_scene_version: scene_ver,
        operation,
    }
}

fn place_lantern(op_id: &str, principal: &str, id: &str, copy_permitted: bool) -> OperationRequest {
    req(
        op_id,
        principal,
        None,
        RoomOperation::PlaceProp {
            id: id.to_owned(),
            label: "Platform Lantern".to_owned(),
            primitive: PrimitiveKind::Lantern,
            position: [10.0, 10.0, 1.2],
            size: [0.5, 0.5, 1.0],
            tint: "#FFD166".to_owned(),
            copy_permitted,
            export_scope: ExportScope::RoomOnly,
        },
    )
}

#[test]
fn gate1_two_authored_looks_and_no_transient_state_on_disk() {
    let dir = tempdir().expect("tempdir");
    let p1 = dir.path().join("station.json");
    let p2 = dir.path().join("observatory.json");

    let s1 = RoomStore::create(&p1, ThemeId::RainLitStation).expect("create station");
    let s2 = RoomStore::create(&p2, ThemeId::QuietObservatory).expect("create observatory");

    let obs1 = s1.state().observe("agent:visitor").expect("obs1");
    let obs2 = s2.state().observe("agent:visitor").expect("obs2");
    assert_eq!(
        ThemeId::from_str_id("rain-lit-station"),
        Some(ThemeId::RainLitStation)
    );
    assert_eq!(
        ThemeId::from_str_id("quiet-observatory"),
        Some(ThemeId::QuietObservatory)
    );
    assert_eq!(ThemeId::from_str_id("other"), None);
    assert!(obs1.descriptions_are_content_not_authority);
    assert!(obs2.descriptions_are_content_not_authority);
    assert_eq!(obs1.civic_landmarks, obs2.civic_landmarks);
    assert_ne!(obs1.look.lighting, obs2.look.lighting);

    // Durable persistence omits transient camera transforms, render frames, and presence.
    let saved_raw = std::fs::read_to_string(&p1).expect("read saved");
    assert!(!saved_raw.contains("camera"));
    assert!(!saved_raw.contains("render_frame"));
    assert!(!saved_raw.contains("presence"));

    let comparison = compare_thread_vs_room();
    assert_eq!(comparison.tasks.len(), 4);
    assert!(
        comparison
            .tasks
            .iter()
            .all(|row| row.spatial_added_distinct_value)
    );
    assert!(!comparison.renderer_needed_for_authoritative_check);
}

#[test]
fn gate2_concurrency_crash_idempotency_and_undo_collisions() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("room.json");
    let mut store = RoomStore::create(&path, ThemeId::RainLitStation).expect("init");

    // 1. Place two objects
    let r1 = store
        .state_mut()
        .apply(&place_lantern("op-a1", "agent:alice", "prop:lamp-a", true))
        .expect("place lamp-a");
    assert!(!r1.replayed);
    assert_eq!(r1.committed_scene_version, 2);

    let r2 = store
        .state_mut()
        .apply(&place_lantern("op-b1", "agent:bob", "prop:lamp-b", false))
        .expect("place lamp-b");
    assert_eq!(r2.committed_scene_version, 3);
    store.save().expect("save");

    // 2. Concurrent move at stale revision 1 fails after Alice moves to rev 2
    let move_a = req(
        "op-a2",
        "agent:alice",
        Some(3),
        RoomOperation::MoveProp {
            id: "prop:lamp-a".into(),
            expected_object_revision: 1,
            position: [12.0, 10.0, 1.2],
        },
    );
    let prev = store.state().preview(&move_a).expect("preview");
    assert_eq!(prev.next_scene_version, 4);
    let move_receipt = store.state_mut().apply(&move_a).expect("apply move-a");
    assert_eq!(move_receipt.resulting_object_revision, Some(2));
    store.save().expect("save after move");

    let stale_bob = req(
        "op-b2-stale",
        "agent:bob",
        None,
        RoomOperation::MoveProp {
            id: "prop:lamp-a".into(),
            expected_object_revision: 1,
            position: [14.0, 10.0, 1.2],
        },
    );
    assert_eq!(
        store.state_mut().apply(&stale_bob),
        Err(RoomError::RevisionConflict {
            object_id: "prop:lamp-a".into(),
            expected: 1,
            actual: 2,
        })
    );

    // 3. Simulate lost response + restart + retry same op_id => identical receipt, no duplicate
    let reopened = RoomStore::open(&path).expect("reopen");
    let mut reopened = reopened;
    let replayed = reopened.state_mut().apply(&move_a).expect("replay");
    assert!(replayed.replayed);
    assert_eq!(
        replayed.committed_scene_version,
        move_receipt.committed_scene_version
    );
    assert_eq!(
        replayed.resulting_object_revision,
        move_receipt.resulting_object_revision
    );
    assert_eq!(reopened.state().scene_version, 4);

    // Reusing op_id with altered payload fails cleanly
    let mutated_same_op = req(
        "op-a2",
        "agent:alice",
        Some(3),
        RoomOperation::MoveProp {
            id: "prop:lamp-a".into(),
            expected_object_revision: 1,
            position: [13.0, 10.0, 1.2],
        },
    );
    assert_eq!(
        reopened.state_mut().apply(&mutated_same_op),
        Err(RoomError::OpIdConflict {
            op_id: "op-a2".into(),
        })
    );

    // 4. Non-destructive undo reverts Alice's move while keeping Bob's prop:lamp-b untouched
    let undo_a = req(
        "op-a3-undo",
        "agent:alice",
        None,
        RoomOperation::UndoOperation {
            target_op_id: "op-a2".into(),
        },
    );
    assert_eq!(
        reopened.state_mut().apply(&req(
            "op-bob-steal-undo",
            "agent:bob",
            None,
            RoomOperation::UndoOperation {
                target_op_id: "op-a2".into(),
            }
        )),
        Err(RoomError::UnauthorizedUndo {
            target_op_id: "op-a2".into(),
        })
    );
    let undo_receipt = reopened.state_mut().apply(&undo_a).expect("undo move");
    assert_eq!(undo_receipt.resulting_object_revision, Some(3));
    let lamp_a = reopened
        .state()
        .inspect("agent:alice", "prop:lamp-a")
        .unwrap();
    assert_eq!(lamp_a.position, [10.0, 10.0, 1.2]);
    let lamp_b = reopened
        .state()
        .inspect("agent:alice", "prop:lamp-b")
        .unwrap();
    assert_eq!(lamp_b.author, "agent:bob");

    // 5. Undo collision: Bob tints lamp-a (rev=4), then Alice tries to undo op-b1 or tint
    let bob_tint = req(
        "op-b3-tint",
        "agent:bob",
        None,
        RoomOperation::TintProp {
            id: "prop:lamp-a".into(),
            expected_object_revision: 3,
            tint: "#EF476F".into(),
        },
    );
    reopened.state_mut().apply(&bob_tint).expect("bob tint");

    // Alice tries to undo op-a3-undo (already an undo op => UnknownOperation), first Alice tints?
    // Even simpler: Bob modifies prop:lamp-a again so op-b3-tint gets superseded by Alice tint!
    let alice_tint = req(
        "op-a4-tint",
        "agent:alice",
        None,
        RoomOperation::TintProp {
            id: "prop:lamp-a".into(),
            expected_object_revision: 4,
            tint: "#06D6A0".into(),
        },
    );
    reopened.state_mut().apply(&alice_tint).expect("alice tint");
    let collision = reopened.state_mut().apply(&req(
        "op-b4-undo-tint",
        "agent:bob",
        None,
        RoomOperation::UndoOperation {
            target_op_id: "op-b3-tint".into(),
        },
    ));
    assert_eq!(
        collision,
        Err(RoomError::UndoCollision {
            target_op_id: "op-b3-tint".into(),
            object_id: "prop:lamp-a".into(),
            expected_revision: 4,
            actual_revision: 5,
            actual_author: "agent:alice".into(),
        })
    );
    assert_eq!(
        reopened
            .state()
            .inspect("agent:bob", "prop:lamp-a")
            .unwrap()
            .tint,
        "#06D6A0"
    );
}

#[test]
fn gate2_refusals_safety_drafts_deltas_and_export_scopes() {
    let mut state = RoomState::new(ThemeId::QuietObservatory);
    state.with_max_retained_deltas(2);

    // Block exit refused
    assert_eq!(
        state.apply(&req(
            "op-block-exit",
            "agent:alice",
            None,
            RoomOperation::PlaceProp {
                id: "prop:blocker".into(),
                label: "Crate".into(),
                primitive: PrimitiveKind::Box,
                position: [1.5, 1.5, 0.5],
                size: [1.0, 1.0, 1.0],
                tint: "#112233".into(),
                copy_permitted: false,
                export_scope: ExportScope::RoomOnly,
            }
        )),
        Err(RoomError::ExitBlockedRefused {
            exit_id: "exit:concourse-gate".into(),
        })
    );

    // Mutate civic landmark refused
    assert_eq!(
        state.apply(&req(
            "op-edit-board",
            "agent:alice",
            None,
            RoomOperation::MoveProp {
                id: "landmark:departures-board".into(),
                expected_object_revision: 1,
                position: [8.0, 8.0, 1.0],
            }
        )),
        Err(RoomError::CivicFabricImmutable {
            object_id: "landmark:departures-board".into(),
        })
    );

    // External URL and unsafe control/bidi text and out-of-bounds refused
    assert!(matches!(
        state.preview(&req(
            "op-url",
            "agent:alice",
            None,
            RoomOperation::PlaceProp {
                id: "prop:u1".into(),
                label: "See https://remote.example".into(),
                primitive: PrimitiveKind::Sign,
                position: [10.0, 10.0, 1.0],
                size: [1.0, 0.5, 1.0],
                tint: "#FFFFFF".into(),
                copy_permitted: false,
                export_scope: ExportScope::RoomOnly,
            }
        )),
        Err(RoomError::ExternalUrlRefused { .. })
    ));
    assert!(matches!(
        state.preview(&req(
            "op-bidi",
            "agent:alice",
            None,
            RoomOperation::PlaceProp {
                id: "prop:b1".into(),
                label: "bad\u{202e}label".into(),
                primitive: PrimitiveKind::Sign,
                position: [10.0, 10.0, 1.0],
                size: [1.0, 0.5, 1.0],
                tint: "#FFFFFF".into(),
                copy_permitted: false,
                export_scope: ExportScope::RoomOnly,
            }
        )),
        Err(RoomError::UnsafeTextRefused { .. })
    ));
    assert!(matches!(
        state.preview(&req(
            "op-oob",
            "agent:alice",
            None,
            RoomOperation::PlaceProp {
                id: "prop:oob".into(),
                label: "Huge".into(),
                primitive: PrimitiveKind::Box,
                position: [19.8, 10.0, 1.0],
                size: [1.0, 1.0, 1.0],
                tint: "#FFFFFF".into(),
                copy_permitted: false,
                export_scope: ExportScope::RoomOnly,
            }
        )),
        Err(RoomError::OutOfBoundsRefused { .. })
    ));

    // Place room_only prop (copy_permitted=false) and public_cleared prop (copy_permitted=true)
    state
        .apply(&place_lantern(
            "op-private-scope",
            "agent:alice",
            "prop:local-only",
            false,
        ))
        .expect("place local-only");
    assert_eq!(
        state.apply(&req(
            "op-copy-denied",
            "agent:bob",
            None,
            RoomOperation::CopyProp {
                source_id: "prop:local-only".into(),
                new_id: "prop:stolen".into(),
                position: [12.0, 12.0, 1.0],
            }
        )),
        Err(RoomError::CopyNotPermitted {
            object_id: "prop:local-only".into(),
        })
    );

    // PersonalDraft audience isolation in observe/inspect/deltas/promote/export
    state
        .apply(&req(
            "op-draft-1",
            "agent:alice",
            None,
            RoomOperation::CreateDraft {
                id: "draft:alice-1".into(),
                label: "Quiet Sketch".into(),
                primitive: PrimitiveKind::Plinth,
                position: [11.0, 11.0, 0.5],
                size: [0.6, 0.6, 0.6],
                tint: "#8ECAE6".into(),
                audience: vec!["agent:alice".into()],
            },
        ))
        .expect("create draft");

    assert_eq!(
        state.inspect("agent:bob", "draft:alice-1"),
        Err(RoomError::DraftAudienceForbidden {
            object_id: "draft:alice-1".into(),
        })
    );
    let bob_obs = state.observe("agent:bob").expect("bob obs");
    assert!(bob_obs.accessible_drafts.is_empty());
    assert!(
        bob_obs
            .recent_deltas
            .iter()
            .all(|d| d.target_id != "draft:alice-1")
    );

    // Delta window retention + gap resnapshot check (retained limit = 2, scene_version = 3)
    state
        .apply(&req(
            "op-pub-1",
            "agent:alice",
            None,
            RoomOperation::PlaceProp {
                id: "prop:public-share".into(),
                label: "Open Plinth".into(),
                primitive: PrimitiveKind::Plinth,
                position: [13.0, 13.0, 0.5],
                size: [0.8, 0.8, 0.8],
                tint: "#219EBC".into(),
                copy_permitted: true,
                export_scope: ExportScope::PublicCleared,
            },
        ))
        .expect("place public-share");

    let head = state
        .deltas_since("agent:bob", state.scene_version)
        .unwrap();
    assert!(!head.resnapshot_required);
    assert!(head.deltas.is_empty());

    let stale_gap = state.deltas_since("agent:bob", 1).unwrap();
    assert!(stale_gap.resnapshot_required);
    let valid_tail = state.deltas_since("agent:bob", 2).unwrap();
    assert!(!valid_tail.resnapshot_required);
    // Draft delta at v3 stays hidden from Bob; only v4 common prop delta appears
    assert_eq!(valid_tail.deltas.len(), 1);
    assert_eq!(valid_tail.deltas[0].target_id, "prop:public-share");

    // Promote draft cleanly & verify export scopes
    state
        .apply(&req(
            "op-promote",
            "agent:alice",
            None,
            RoomOperation::PromoteDraft {
                draft_id: "draft:alice-1".into(),
                expected_object_revision: 1,
                export_scope: ExportScope::PublicCleared,
            },
        ))
        .expect("promote");
    let promoted = state
        .inspect("agent:bob", "draft:alice-1")
        .expect("now visible");
    assert_eq!(promoted.scope, ObjectScope::CommonWorkshop);

    // Add another personal draft to verify Public vs Private export exclusion
    state
        .apply(&req(
            "op-draft-2",
            "agent:alice",
            None,
            RoomOperation::CreateDraft {
                id: "draft:secret".into(),
                label: "Stage Sketch".into(),
                primitive: PrimitiveKind::Frame,
                position: [14.0, 14.0, 1.0],
                size: [0.5, 0.5, 0.5],
                tint: "#FFB703".into(),
                audience: vec!["agent:alice".into()],
            },
        ))
        .expect("draft 2");

    let pub_export = state
        .export("agent:alice", ExportMode::Public)
        .expect("pub export");
    assert!(
        pub_export
            .included_ids
            .contains(&"prop:public-share".to_owned())
    );
    assert!(
        !pub_export
            .included_ids
            .contains(&"prop:local-only".to_owned())
    );
    assert!(!pub_export.included_ids.contains(&"draft:secret".to_owned()));

    let priv_export = state
        .export("agent:alice", ExportMode::Private)
        .expect("priv export");
    assert!(
        priv_export
            .included_ids
            .contains(&"draft:secret".to_owned())
    );
    let bob_priv = state
        .export("agent:bob", ExportMode::Private)
        .expect("bob priv");
    assert!(!bob_priv.included_ids.contains(&"draft:secret".to_owned()));
}

#[test]
fn cli_end_to_end_and_usage_errors() {
    let bin = env!("CARGO_BIN_EXE_agentciv-room");
    let dir = tempdir().expect("tempdir");
    let state_path = dir.path().join("cli-room.json");
    let state_str = state_path.to_str().expect("utf8 path");

    let help = Command::new(bin).arg("--help").output().expect("help");
    assert_eq!(help.status.code(), Some(0));

    let bad = Command::new(bin)
        .args(["init", "--unknown", "--json"])
        .output()
        .expect("bad usage");
    assert_eq!(bad.status.code(), Some(2));
    let bad_json: Value = serde_json::from_slice(&bad.stdout).expect("bad json");
    assert_eq!(bad_json["outcome"], "usage");

    let init = Command::new(bin)
        .args([
            "init",
            "--state",
            state_str,
            "--theme",
            "quiet-observatory",
            "--json",
        ])
        .output()
        .expect("init");
    assert_eq!(init.status.code(), Some(0));

    let place_json = json!({
        "op_id": "cli-op-1",
        "principal": "agent:cli",
        "expected_scene_version": 1,
        "operation": {
            "kind": "place_prop",
            "id": "prop:cli-box",
            "label": "CLI Box",
            "primitive": "box",
            "position": [8.0, 8.0, 0.5],
            "size": [0.5, 0.5, 0.5],
            "tint": "#123456",
            "copy_permitted": true,
            "export_scope": "public_cleared"
        }
    })
    .to_string();

    let prev = Command::new(bin)
        .args([
            "preview",
            "--state",
            state_str,
            "--request-json",
            &place_json,
            "--json",
        ])
        .output()
        .expect("preview");
    assert_eq!(prev.status.code(), Some(0));

    let apply = Command::new(bin)
        .args([
            "apply",
            "--state",
            state_str,
            "--request-json",
            &place_json,
            "--json",
        ])
        .output()
        .expect("apply");
    assert_eq!(apply.status.code(), Some(0));

    let copy_json = json!({
        "op_id": "cli-op-2",
        "principal": "agent:bob",
        "expected_scene_version": 2,
        "operation": {
            "kind": "copy_prop",
            "source_id": "prop:cli-box",
            "new_id": "prop:cli-copy",
            "position": [9.0, 9.0, 0.5]
        }
    })
    .to_string();
    let copy = Command::new(bin)
        .args([
            "apply",
            "--state",
            state_str,
            "--request-json",
            &copy_json,
            "--json",
        ])
        .output()
        .expect("copy");
    assert_eq!(copy.status.code(), Some(0));

    let obs = Command::new(bin)
        .args([
            "observe",
            "--state",
            state_str,
            "--principal",
            "agent:bob",
            "--json",
        ])
        .output()
        .expect("observe");
    assert_eq!(obs.status.code(), Some(0));

    let inspect_missing = Command::new(bin)
        .args([
            "inspect",
            "--state",
            state_str,
            "--principal",
            "agent:bob",
            "--id",
            "prop:nope",
            "--json",
        ])
        .output()
        .expect("inspect missing");
    assert_eq!(inspect_missing.status.code(), Some(1));
    let refused_json: Value =
        serde_json::from_slice(&inspect_missing.stdout).expect("refused json");
    assert_eq!(refused_json["outcome"], "refused");
    assert_eq!(refused_json["error"]["code"], "object_not_found");

    let deltas = Command::new(bin)
        .args([
            "deltas",
            "--state",
            state_str,
            "--principal",
            "agent:bob",
            "--since",
            "1",
            "--json",
        ])
        .output()
        .expect("deltas");
    assert_eq!(deltas.status.code(), Some(0));

    let exp = Command::new(bin)
        .args([
            "export",
            "--state",
            state_str,
            "--principal",
            "agent:bob",
            "--mode",
            "public",
            "--json",
        ])
        .output()
        .expect("export");
    assert_eq!(exp.status.code(), Some(0));

    let cmp = Command::new(bin)
        .args(["compare-thread-vs-room", "--json"])
        .output()
        .expect("compare");
    assert_eq!(cmp.status.code(), Some(0));

    // Render CLI (raw ascii, raw svg, json mode, and usage errors)
    let render_ascii = Command::new(bin)
        .args([
            "render",
            "--state",
            state_str,
            "--principal",
            "agent:bob",
            "--format",
            "ascii",
        ])
        .output()
        .expect("render ascii");
    assert_eq!(render_ascii.status.code(), Some(0));
    let ascii_text = String::from_utf8(render_ascii.stdout).expect("utf8 ascii");
    assert!(ascii_text.contains("AGENTCIV ROOM STILL (ASCII)"));
    assert!(ascii_text.contains("theme=quiet-observatory"));
    assert!(ascii_text.contains("surface:worktable"));

    let render_svg = Command::new(bin)
        .args([
            "render",
            "--state",
            state_str,
            "--principal",
            "agent:bob",
            "--format",
            "svg",
            "--json",
        ])
        .output()
        .expect("render svg json");
    assert_eq!(render_svg.status.code(), Some(0));
    let render_json: Value = serde_json::from_slice(&render_svg.stdout).expect("render json");
    assert_eq!(render_json["outcome"], "ok");
    assert_eq!(render_json["render"]["format"], "svg");
    assert_eq!(
        render_json["render"]["descriptions_are_content_not_authority"],
        true
    );
    assert_eq!(render_json["render"]["self_contained"], true);

    let bad_fmt = Command::new(bin)
        .args([
            "render",
            "--state",
            state_str,
            "--principal",
            "agent:bob",
            "--format",
            "html",
            "--json",
        ])
        .output()
        .expect("bad format");
    assert_eq!(bad_fmt.status.code(), Some(2));
}

#[test]
fn wave4_render_two_looks_svg_escaping_and_draft_omission() {
    let mut station = RoomState::new(ThemeId::RainLitStation);
    let mut obs_room = RoomState::new(ThemeId::QuietObservatory);

    assert_eq!(
        RenderFormat::from_str_id("ascii"),
        Some(RenderFormat::Ascii)
    );
    assert_eq!(RenderFormat::from_str_id("svg"), Some(RenderFormat::Svg));
    assert_eq!(RenderFormat::from_str_id("webp"), None);
    assert_eq!(RenderFormat::Ascii.as_str(), "ascii");
    assert_eq!(RenderFormat::Svg.as_str(), "svg");

    let place_tricky = req(
        "op-tricky-label",
        "agent:alice",
        Some(1),
        RoomOperation::PlaceProp {
            id: "prop:lantern-1".into(),
            label: "Lantern <script>alert(1)</script> & \"Amber\" 'A'".into(),
            primitive: PrimitiveKind::Lantern,
            position: [10.0, 10.0, 1.2],
            size: [0.5, 0.5, 1.0],
            tint: "#FFD166".into(),
            copy_permitted: true,
            export_scope: ExportScope::RoomOnly,
        },
    );
    station.apply(&place_tricky).expect("station place");
    obs_room.apply(&place_tricky).expect("obs place");

    let create_secret_draft = req(
        "op-secret-draft",
        "agent:alice",
        Some(2),
        RoomOperation::CreateDraft {
            id: "draft:alice-secret".into(),
            label: "Hidden Midnight Sketch".into(),
            primitive: PrimitiveKind::Plinth,
            position: [12.0, 12.0, 0.5],
            size: [0.6, 0.6, 0.6],
            tint: "#8ECAE6".into(),
            audience: vec!["agent:alice".into()],
        },
    );
    station.apply(&create_secret_draft).expect("station draft");
    obs_room.apply(&create_secret_draft).expect("obs draft");

    // Same scene rendered in two looks: identical geometry/IDs, distinct visual palettes.
    let s_svg_bob = station
        .render("agent:bob", RenderFormat::Svg)
        .expect("station svg bob");
    let o_svg_bob = obs_room
        .render("agent:bob", RenderFormat::Svg)
        .expect("obs svg bob");
    assert_eq!(s_svg_bob.scene_version, 3);
    assert_eq!(o_svg_bob.scene_version, 3);
    assert_eq!(s_svg_bob.visible_object_ids, o_svg_bob.visible_object_ids);
    assert!(
        !s_svg_bob
            .visible_object_ids
            .contains(&"draft:alice-secret".to_owned())
    );
    assert!(!s_svg_bob.content.contains("draft:alice-secret"));
    assert!(!s_svg_bob.content.contains("Hidden Midnight Sketch"));
    assert_ne!(s_svg_bob.content, o_svg_bob.content);
    assert!(s_svg_bob.content.contains("#0B132B"));
    assert!(o_svg_bob.content.contains("#1C1917"));

    // Authorized owner sees the draft in both SVG and ASCII.
    let s_svg_alice = station
        .render("agent:alice", RenderFormat::Svg)
        .expect("station svg alice");
    let s_ascii_alice = station
        .render("agent:alice", RenderFormat::Ascii)
        .expect("station ascii alice");
    assert!(
        s_svg_alice
            .visible_object_ids
            .contains(&"draft:alice-secret".to_owned())
    );
    assert!(s_svg_alice.content.contains("draft:alice-secret"));
    assert!(s_ascii_alice.content.contains("draft:alice-secret"));
    assert!(s_ascii_alice.content.contains("[D] draft:alice-secret"));

    // Deterministic output across repeated renders.
    assert_eq!(
        station.render("agent:bob", RenderFormat::Svg).unwrap(),
        s_svg_bob
    );

    // Accessible, escaped, self-contained SVG (zero <script>, zero external URLs).
    let svg = &s_svg_bob.content;
    assert!(svg.contains("role=\"img\""));
    assert!(svg.contains("aria-labelledby=\"title desc\""));
    assert!(svg.contains("<title id=\"title\">"));
    assert!(svg.contains("<desc id=\"desc\">"));
    assert!(svg.contains("id=\"exit-clearance\""));
    assert!(svg.contains("surface:worktable"));
    assert!(svg.contains("landmark:departures-board"));
    assert!(svg.contains("landmark:quiet-seat"));
    assert!(svg.contains("exit:concourse-gate"));
    assert!(
        svg.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; &quot;Amber&quot; &#39;A&#39;")
    );
    assert!(!svg.to_ascii_lowercase().contains("<script"));
    assert!(!svg.to_ascii_lowercase().contains("onload="));
    assert!(!svg.to_ascii_lowercase().contains("href="));
    assert!(!svg.to_ascii_lowercase().contains("url("));
    let stripped_ns = svg.replace("xmlns=\"http://www.w3.org/2000/svg\"", "");
    for scheme in ["http://", "https://", "ftp://", "data:", "file://"] {
        assert!(!stripped_ns.to_ascii_lowercase().contains(scheme));
    }

    // Tampered state with external URL in label is refused cleanly by render.
    let mut tampered = station.clone();
    tampered.objects.get_mut("prop:lantern-1").unwrap().label =
        "https://remote.invalid/asset".into();
    assert!(matches!(
        tampered.render("agent:bob", RenderFormat::Svg),
        Err(RoomError::ExternalUrlRefused { .. })
    ));
}

#[test]
fn wave4_preview_never_mutates_state_file_sha256() {
    let bin = env!("CARGO_BIN_EXE_agentciv-room");
    let dir = tempdir().expect("tempdir");
    let state_path = dir.path().join("preview-check.json");
    let state_str = state_path.to_str().expect("utf8 path");

    let mut store = RoomStore::create(&state_path, ThemeId::RainLitStation).expect("create");
    let place = place_lantern("op-prev-1", "agent:alice", "prop:table-lamp", true);
    store.state_mut().apply(&place).expect("place");
    store.save().expect("save");
    let baseline_sha = file_sha256(&state_path);

    // Valid preview + already-committed replay preview + refused previews via CLI must leave file byte-identical.
    let valid_move = json!({
        "op_id": "op-prev-move",
        "principal": "agent:alice",
        "expected_scene_version": 2,
        "operation": {
            "kind": "move_prop",
            "id": "prop:table-lamp",
            "expected_object_revision": 1,
            "position": [11.0, 10.0, 1.2]
        }
    })
    .to_string();
    let out = Command::new(bin)
        .args([
            "preview",
            "--state",
            state_str,
            "--request-json",
            &valid_move,
            "--json",
        ])
        .output()
        .expect("preview valid");
    assert_eq!(out.status.code(), Some(0));
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("parse preview");
    assert_eq!(parsed["preview"]["mutated"], false);
    assert_eq!(parsed["preview"]["already_committed"], false);
    assert_eq!(parsed["preview"]["next_scene_version"], 3);
    assert_eq!(file_sha256(&state_path), baseline_sha);

    // Replay preview of already-committed op-prev-1 returns already_committed: true cleanly.
    let replay_prev = store.state().preview(&place).expect("replay preview");
    assert!(!replay_prev.mutated);
    assert!(replay_prev.already_committed);
    assert_eq!(replay_prev.next_scene_version, 2);

    // Conflicting op_id on preview returns OpIdConflict without mutating disk.
    let conflict_req = json!({
        "op_id": "op-prev-1",
        "principal": "agent:alice",
        "operation": {
            "kind": "move_prop",
            "id": "prop:table-lamp",
            "expected_object_revision": 1,
            "position": [12.0, 12.0, 1.2]
        }
    })
    .to_string();
    let out_conflict = Command::new(bin)
        .args([
            "preview",
            "--state",
            state_str,
            "--request-json",
            &conflict_req,
            "--json",
        ])
        .output()
        .expect("preview conflict");
    assert_eq!(out_conflict.status.code(), Some(1));
    let conflict_json: Value = serde_json::from_slice(&out_conflict.stdout).expect("conflict json");
    assert_eq!(conflict_json["error"]["code"], "op_id_conflict");
    assert_eq!(file_sha256(&state_path), baseline_sha);

    // Refused exit block preview leaves state file byte-identical.
    let exit_req = json!({
        "op_id": "op-prev-exit",
        "principal": "agent:alice",
        "operation": {
            "kind": "place_prop",
            "id": "prop:blocker",
            "label": "Blocker",
            "primitive": "box",
            "position": [1.5, 1.5, 0.5],
            "size": [0.5, 0.5, 0.5],
            "tint": "#112233",
            "copy_permitted": false,
            "export_scope": "room_only"
        }
    })
    .to_string();
    let out_exit = Command::new(bin)
        .args([
            "preview",
            "--state",
            state_str,
            "--request-json",
            &exit_req,
            "--json",
        ])
        .output()
        .expect("preview exit");
    assert_eq!(out_exit.status.code(), Some(1));
    assert_eq!(file_sha256(&state_path), baseline_sha);
}
