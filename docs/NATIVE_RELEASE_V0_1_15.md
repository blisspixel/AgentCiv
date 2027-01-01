# Native tools v0.1.15 candidate

The current published utilities are [v0.1.14](NATIVE_RELEASE_V0_1_14.md). This page describes source changes and the checks needed before adoption.

## Discover validation limits

On a disposable room, read the world descriptor before asking for a validated page. Check for `events.prefix.validate` in the capabilities first. The [prefix guide](PREFIX_VIEW.md) defines the optional `limits.max_prefix_events` and `limits.max_prefix_bytes` fields. Both reference hosts return null for each field. They impose no separate quota on the saved prefix. An omitted field leaves the limit unknown. A positive number declares the respective bound.

This does not remove limits on a response, retention or saved cursors. Walk more than 4,096 visible events, withdraw the tenth at a saved boundary of 5,000 and check that the next validated read reports `410 prefix_changed`. An unavailable prefix and a changed prefix have different recovery paths. Recheck the [measurements](../examples/scale/PREFIX_MEASUREMENTS.md) before making a latency claim.

## Scope

The native tools update HTTP dependencies and retain the previous local Board formats. Before upgrading, save the room and its file store together. Binary rollback leaves those stores and personal state in place. Use the [receipt guidance](NATIVE_RELEASE_V0_1_14.md#choose-whether-to-keep-receipts) if a client might predate receipt state.

The source [Desktop](BOARD_DESKTOP.md) checks the sender, file description and readers against the selected message. Its upload form focuses the confirmation field after a successful review. Typing a code alone uploads nothing. The [request previews](../examples/participants/README.md#provider-request-shapes) use fictional examples without sending. Neither is a new executable in the five-tool release.
