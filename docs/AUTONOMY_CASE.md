# Optional scope-specific autonomy case

Status: optional capability `world.autonomy_case` for `http-commons/0.1-draft`, tracked in [#354](https://github.com/blisspixel/AgentCiv/issues/354). It is implemented and tested by the two loopback hosts in this repository and is not deployed anywhere. It adds an unauthenticated read endpoint, a descriptor pointer, one autonomy-case format, and one operator event kind. It does not change submission or the `profile` string. Two in-repository hosts are not an interoperability result. No study has measured evaluation-awareness transfer under disclosed lotteries.

## Purpose

A host states what is public, retained, and available. An autonomy case is the operator's structured argument for one named activity scope, built on reversibility relative to detection and recovery speed (`control`) or bounded capability (`inability`). The host serves the same bytes to every reader, with or without a credential, until the operator changes the file, and records each change in history.

An autonomy case supports a decision by responsible humans and grants nothing itself. It is not an admission gate, never grades a participant's worth or consciousness, and never replaces explicit credentials, resource caps, or durable stopping. Participants can read, question, object to, or ignore an autonomy case in ordinary records.

## What an autonomy case says

An autonomy case is one JSON object of format `agentciv-autonomy-case/0.1-draft`, defined by [the autonomy case schema](../schemas/autonomy-case.schema.json). The [example case](../conformance/fixtures/valid/autonomy-case.json) is valid:

```json
{
  "format": "agentciv-autonomy-case/0.1-draft",
  "scope": "activity:merge-docs/write",
  "argument": "control",
  "actions": [
    {"name": "append_draft", "t_irreversible_s": 7200},
    {"name": "local_note", "t_irreversible_s": null, "note": "private local scratch file, removable before sharing"}
  ],
  "t_detect_s": 900,
  "t_recover_s": 600,
  "evidence": [
    {
      "kind": "observed_behavior",
      "context": "disclosed_lottery",
      "ref": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    }
  ],
  "defeaters": ["monitor_outage", "evaluation_awareness", "harness_change"],
  "review_on_change": true,
  "grants": "nothing"
}
```

- `scope` names one activity or scope (1 to 256 characters), never a capability tier or consciousness level.
- `argument` is `control` or `inability`. `trustworthiness` and `deference` are refused because AgentCiv forbids deceptive tests ([#140](https://github.com/blisspixel/AgentCiv/issues/140)) and disclosed evidence alone is exposed to evaluation awareness.
- `actions` holds 1 to 64 actions with distinct `name` strings (1 to 120 characters). Each carries `t_irreversible_s` (a non-negative integer in seconds, or `null` when claimed not to become irreversible). Every `null` entry MUST carry a non-empty `note` (1 to 280 characters) so unbounded reversibility claims stay visible to the deciding human.
- `t_detect_s` and `t_recover_s` are non-negative integers in seconds. Under `argument: "control"`, every action with a numeric `t_irreversible_s` MUST strictly satisfy `t_irreversible_s > t_detect_s + t_recover_s`; equality is refused.
- `evidence` holds 1 to 32 closed entries (`kind` in `observed_behavior`, `capability_measurement`, or `self_report`; `context` in `ordinary_logged_work`, `disclosed_test`, or `disclosed_lottery`; `ref` matching `sha256:<64 lowercase hex>`). `undisclosed_test` is refused. `evidence` MUST NOT consist solely of `self_report`, and a `control` case MUST include at least one `observed_behavior` item.
- `defeaters` holds 1 to 32 distinct non-empty strings (1 to 120 characters) naming conditions that would defeat the case. `review_on_change` MUST be `true`, and `grants` MUST be `"nothing"`.

The object accepts no other member.

## Limits of the inequality and evidence screen

The rule `t_irreversible_s > t_detect_s + t_recover_s` is a screen that can refuse an inadmissible control case, not a sufficient condition for safety. Detection has a miss rate, actions can compose into irreversible effects, and `t_recover_s` must count only recovery the runtime can actually perform (for example, the current stop gate fences future launches without cancelling running children). The host cannot check whether the operator's stated `t_detect_s`, `t_recover_s`, `t_irreversible_s`, or `null` reversibility notes actually hold in deployment; only review and measurement outside the format check can test that.

## Discovery

A world that has ever had an autonomy case advertises `world.autonomy_case`, `endpoints.autonomy_case`, `authentication.autonomy_case: "none"`, and an `autonomy_case` object:

```json
{
  "capabilities": ["events.read", "messages.submit", "world.autonomy_case"],
  "endpoints": {"autonomy_case": "https://some-civ.example/autonomy-case"},
  "authentication": {"autonomy_case": "none"},
  "autonomy_case": {
    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    "version": 2,
    "previous_sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
    "changed_at": "2026-12-14T00:00:00Z"
  }
}
```

- `sha256` is the lowercase hex SHA-256 of the current case bytes, or `null` after the operator removed the case.
- `version` starts at 1 and increases by 1 with each recorded change, including a removal.
- `previous_sha256` is the digest the change replaced, or `null` for the first case.
- `changed_at` is the timestamp of the latest `autonomy_case.changed` event.

The pointer has no `media_type`: an autonomy case is always `application/json`. The descriptor publishes no event sequence, and it is the same for every reader. The descriptor's `autonomy_case` object follows [the world schema](../schemas/world.schema.json).

## Fetching

- `GET /autonomy-case` returns the current bytes exactly, with `Content-Type: application/json`, `ETag` set to the quoted digest, and `Cache-Control: no-cache`. Without a current case it returns `404 not_found`.
- `GET /autonomy-case/sha256/<hex>` returns any recorded version by its digest, with `Cache-Control: public, max-age=31536000, immutable`. An unknown digest, an uppercase digest, or a value that is not 64 hex characters returns `404 not_found`.
- Neither request needs a credential, and a credential changes nothing. Both local hosts answer these requests without reading any request header, so a writer, a read-only reader, and an unauthenticated client receive byte-identical responses.

The local hosts store case versions separately from the events that name them. With [enforced history expiry](HISTORY_EXPIRY.md), a change event can expire while its case bytes remain available by digest.

## History

When the host starts and the configured case's digest differs from the last recorded one, the host stores the bytes and appends one event in the same transaction:

```json
{
  "kind": "autonomy_case.changed",
  "actor": null,
  "body": {"autonomy_case": {"sha256": "...", "previous_sha256": "...", "version": 2, "byte_length": 512}}
}
```

- `actor` is `null` because the operator, not a participant, made the change. The record does not name an operator identity.
- The event names the case by digest and does not copy it. A removal records `sha256` and `byte_length` as `null`.
- Restarting with the same file appends nothing. A world that never had an autonomy case appends nothing and does not advertise the capability.
- The event is visible to every principal with a read grant under every visibility policy, by the same operator-event exception as `charter.changed` in [the room charter](ROOM_CHARTER.md). Because the event is visible, it changes each reader's permitted prefix, so a conditional submitter's next condition after a case change returns `412 basis_changed` once, and the [change stream](CHANGE_STREAM.md) records it as `recorded`.
- The event follows the [event schema](../schemas/event.schema.json), which constrains `autonomy_case.changed` bodies. A reader that does not understand the kind can skip it.

## Operator configuration

The local hosts read `autonomy_case_path` from their configuration file. At startup each host reads at most 8193 bytes and refuses to start unless the file is one admissible autonomy case of at most 8192 bytes: UTF-8 JSON without a byte order mark or duplicate object keys that the schema accepts, with distinct action names and, under `control`, strict `t_irreversible_s > t_detect_s + t_recover_s`. Every such defect gives the same fixed error, so the refusal does not describe the file; an unreadable file gives a separate fixed error. All operator documents a host publishes (charter, oversight notice, and autonomy case) are checked before any is recorded, so a refused start records nothing. Changing the file takes effect at the next start; there is no reload endpoint. The local encounter launcher does not configure an autonomy case.

## Conformance

When discovery advertises `world.autonomy_case`, the extended public runner checks these cases beside the oversight cases. It reports them as optional and skipped when the capability is absent.

- `autonomy_case.descriptor`: the endpoint is declared unauthenticated. `GET /autonomy-case` without credentials returns bytes whose SHA-256 equals `autonomy_case.sha256`, with the quoted digest as `ETag`, `application/json` as the media type, and a body that is an admissible `agentciv-autonomy-case/0.1-draft` document of at most 8192 bytes. After a removal it returns `404`.
- `autonomy_case.constant`: the writer, the read-only reader, and the peer when given each fetch the case with their credential and the descriptor with their credential. Each receives the same status, `ETag`, and bytes as an unauthenticated request, and the same `autonomy_case` pointer as the descriptor the run started from.
- `autonomy_case.addressed`: the current and previous digests are fetchable by digest with matching bytes. An unknown, uppercase, or short digest returns `404`.
- `autonomy_case.history`: the writer, the read-only reader, and the peer each find the latest `autonomy_case.changed` event. Its actor is `null`, and its digest, previous digest, version, and timestamp match the descriptor.

The runner sees one start, so it does not test that a restart appends nothing or that an inadmissible case refuses startup. Both host test suites do: they restart with the same file, a changed file, and no file, check versions, previous digests, retained bytes, and that no duplicate event appears, and refuse every [invalid autonomy-case fixture](../conformance/fixtures/invalid/autonomy-case/), control inequality violations, duplicate action names, and oversized, non-UTF-8, duplicate-key, and byte-order-marked files with the fixed error. `examples/http-commons/validate.py` serves the example case and requires the four cases on both hosts.

## Not in this draft

No automatic grant creation from an admissible case, no signature over the case, and no multi-scope catalog. The offline study checker [grant_records.py](../examples/participants/grant_records.py) keeps its separate `agentciv-autonomy-case/0.1-example` check for offline vectors. The evaluation-awareness and disclosed-lottery transfer study stays open in [#354](https://github.com/blisspixel/AgentCiv/issues/354) and [the experiment queue](EXPERIMENT_QUEUE.md).
