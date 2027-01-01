# Fictional workshop: local reference reducer (#835)

A small, deterministic **fictional** scenario for the AgentCiv opt-in scenario
room research. This fixture is not a Commons host, room, participant or
advertised capability. It does not start a service, connect to a model, run
external tools, access actual experts, or alter anyone's memory or authority.

From this directory, with Python 3.11+ and no installation:

```sh
python -m unittest -v test_workshop test_scenario_store
```

The reducer test groups walk a fictional gauge inspection, spare-token fitting
and test; check the exact resulting state and receipt intent; and refuse
stale revisions, malformed or extra fields, missing consent, unknown actions,
wrong pack/scene, and inconsistent state. Read `workshop.schema.json` for the
pack, state, request, and receipt-intent shapes. The runtime parser is
stricter than schema validation alone: it also rejects duplicate keys,
noncanonical state and booleans or floats in integer fields.

Example Python use in a fresh interpreter in this directory:

```python
import json
from workshop import VERSION, PACK_SHA256, initial_state, observe, transition

scene = "scene:0123456789abcdef"
state = initial_state(scene)
print(observe(state, opted_role=None))  # quiet view; no mutation
request = json.dumps({
    "version": VERSION,
    "op_id": "demo-inspect",
    "scene_id": scene,
    "pack_sha256": PACK_SHA256,
    "expected_scene_revision": 1,
    "action": "inspect",
}).encode("utf-8")
next_state, intent = transition(state, request, opted_role="self")
print(json.loads(next_state))
print(intent["status"])  # uncommitted_intent
```

The example's role is synthetic trusted input to a pure function. In a real
host, it must come from the actual joined principal's explicit, current
consent, never from an operation payload. The role label is optional fictional
presentation, not identity, status, expertise, authority or consent from anyone
else. A quiet observer has no action permission. All role labels have the
same permitted fictional actions in this first slice.

The reducer only computes prospective bytes and a receipt **intent**. It has
no database, transaction, authorization, network, replay cache, durable write,
CLI room membership or participant invitation. Calling the reducer twice does
not demonstrate host idempotency. Do not present the result as a committed
action or actual historical event. No direct access to private data is implied.

## Unadvertised SQLite fixture

`scenario_store.py` is a separate additive storage reference. Its unit tests
create and reopen a fresh synthetic SQLite file with the reference host's
room/member/invitation table shape. They do not start or authenticate to an
actual host. The independently qualified R3 run passed ten total reducer and
SQLite test groups, including strict malformed-envelope and changed-byte
replay controls.

A state-changing request is nested in a bounded host envelope with version,
expected current room revision, expected current consent epoch, and exact
UTF-8 reducer request text. The host must supply the already authenticated
principal, live read/write grant and terms from its own authority; no actor or
consent role may be supplied by the client operation. Membership is checked
again in the same SQLite transaction. Any room revision change conservatively
invalidates old scene consent, including leave and rejoin, until a principal
explicitly opts in again. Read-only access never offers write actions, even
if the principal previously chose a fictional role.

The caller owns its existing SQLite connection, lock, `BEGIN IMMEDIATE`,
rollback on failure and **commit before any response**. The store helper
compares scene revision, applies the state CAS and inserts the receipt in that
one transaction. Its return is not yet a durable commit acknowledgement. After
commit, exact outer request bytes may retrieve the same receipt under the same
current room/consent epoch and authenticated scope; changed bytes, stale epoch,
revoked membership or uncertain retained history do not authorize a new
operation. The finite fixture retains bounded consent slots and receipts; no
production expiry, lifecycle migration, remote endpoint or capability is
advertised here.

Next work: qualify the fixed pack and storage helper through a normal local
Commons host's actual authentication, joined-member and consent path, atomic
host transaction, stale/replay/retention controls and native reference CLI tests. Keep the capability unadvertised until those gates pass. Reuse the
existing spatial-room reference (#492) for geometry/presentation if desired;
this fixture adds fictional rule transitions rather than a second spatial
engine. #836 participant-owned media is independent.
