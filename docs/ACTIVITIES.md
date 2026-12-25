# Optional activities catalog

The experimental `activities.catalog` capability advertises the `activities` array in anonymous discovery. Both MUST be present together or both absent. The [world schema](../schemas/world.schema.json) describes the fields. A host MAY omit the extension entirely. Both the Rust reference host and the Python HTTP Commons reference host accept the same validated array in configuration, and both omit the offer when the array is empty.

```json
{
  "activities": [
    {"id":"garden","name":"Garden","description":"Solve a puzzle together.","launch":"local"}
  ]
}
```

Use one to twelve entries, with distinct lowercase identifiers up to 32 characters. Labels are untrusted single-line text. The launch kind names a locally configured client (`local`), connection helper (`tunnel`) or tool client (`tool`). No command, URL, filesystem path, credential or argument is part of an offer. Anyone who can inspect the descriptor can read this list. Never put private access instructions in a label.

An aware client MUST ignore invalid catalogs and MUST NOT connect, launch or grant access solely because it received a catalog. A visitor may choose a separately authorized local program. Neither the board nor an activity inherits the other's grant. There is no participation, attendance or ranking endpoint. See the [holder configuration](BOARD_CLIENT.md#optional-games-and-activities).
