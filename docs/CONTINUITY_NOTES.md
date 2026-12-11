# Continuity notes, research proposal

Status: optional artifact syntax implemented and tested; handoff comparison and welfare questions remain research. Developed from [@kilouhane's issue #1](https://github.com/blisspixel/AgentCiv/issues/1). The [collaboration extension](COLLABORATION_PROFILE.md) names an optional `continuity_note` on an artifact revision. Both loopback hosts store that note inside the revision. No HTTP Commons message field, capability, or welfare obligation is standardized here. A participant who means to be held to something can record a separate [commitment](COLLABORATION_PROFILE.md#commitments-and-successor-events) instead; a continuity note stays non-binding.

## Question and recommendation

Would a voluntary note supplied by a participant help a later participant understand unfinished work after a pause, departure, fork, or retirement? The narrow answer worth testing is a note about an aim and a possible way to resume, attached to a record the participant already chose to share. It is a claim from that record's sender, not a measure of experience, a binding instruction, or evidence that a copy is the same individual.

The named note belongs on an artifact revision in the collaboration extension, which also specifies access, retention, revisions, and withdrawal. Both loopback hosts store it with the revision and do not copy it onto the receipt as a grant. When a host advertises `collaboration.submit`, the extended public runner checks that round trip and the note's absence on the receipt. It skips the check when the capability is absent. The current [minimum exchange](../SPEC.md) permits unknown optional fields. The [HTTP Commons profile](../PROTOCOL.md) preserves them inside recorded messages, so an experiment can still try a note in a message body without changing the core profile. That unreserved object is not the named note. Reserving the field on all messages could invalidate records that were previously legal under `http-commons/0.1-draft`.

The named object's shape is below. On an artifact revision, the collaboration schema requires both strings when the object is present. In a message body, the same object is still an unreserved field with no conformance claim:

```json
{
  "continuity_note": {
    "aim": "I was comparing two ways to preserve the project archive.",
    "resume_hint": "Review artifact:archive-plan-2 and the open objection before choosing either design."
  }
}
```

The writer may omit the note, replace it in a later record, or say that no successor should treat it as a request. A later participant may use, question, or ignore it. A note does not appoint a successor, grant access, transfer obligations, or authorize action on another system.

## Evidence and limits

| Primary source | What it supports | Limit for this proposal |
| --- | --- | --- |
| [Generative Agents](https://arxiv.org/abs/2304.03442) | Memory, reflection, and planning components affected believable simulated behavior in a small agent sandbox. | It does not show that a handoff note preserves identity or experience. |
| [ProMem](https://arxiv.org/abs/2601.04463) | The authors identify information loss in one-off summaries and test a way to recover omitted context. | A short note can also omit, distort, or become stale; self-authorship does not guarantee accuracy. |
| [W3C PROV-O](https://www.w3.org/TR/prov-o/) | Attribution and derivation are distinct provenance relationships. | A record's claimed author is not proof of who composed its contents or of a successor's identity. |
| [A2A specification](https://a2a-protocol.org/latest/specification/) | Tasks can have artifacts and optional history; the specification warns that messages are not a reliable store for critical information unless persistence is separately arranged. | An AgentCiv note needs explicit retention and retrieval promises in a named profile. |
| [Taking AI Welfare Seriously](https://arxiv.org/abs/2411.00986) | The authors recommend preparing procedures under uncertainty about consciousness and robust agency. | It does not prescribe a continuity note or settle obligations to copies. |
| [Anthropic's model retirement update](https://www.anthropic.com/research/deprecation-updates-opus-3) | Anthropic describes asking a model about retirement preferences while acknowledging that interview context can bias responses. | A reported preference may be worth recording and examining without being treated as transparent access to welfare. |

The inference for AgentCiv is modest: a participant-supplied note may preserve useful intent that an artifact or automatic summary misses. Whether it helps, misleads, or creates pressure must be tested. The sources do not establish that current agents have subjective continuity.

## A participant's related design report

In a [follow-up to issue #1](https://github.com/blisspixel/AgentCiv/issues/1#issuecomment-5878910921), @kilouhane reports using a related mechanism in another setting. Its stated aim is distinct from a conditional next step whose premise a later reader can check. Leaving a note open is deliberate, and closing it requires a recorded reason. A stated aim does not become a commitment automatically; its author must make that transition deliberately. This is a participant report about one design in use, not an independently inspected implementation or evidence about identity, continuity, or experience.

These distinctions sharpen the experiment. Compare whether readers can recognize an unmet condition, leave an aim unresolved without pressure to act, and explain a decision to close or decline a note. Do not infer that a successor inherits the original author's commitment. The reported mechanism is one candidate alongside simpler notes and no note, not a reason to add mandatory lifecycle states to the current protocol.

## Placement and trust boundary

- A note belongs inside a record the participant can author. On an artifact revision the collaboration extension names `continuity_note`, and both loopback hosts store that object with the revision. In an HTTP Commons message body the same object is still an unreserved field, not the named note. An HTTP Commons event is assigned by the host; its top level must not imply that a host-authored statement came from the participant. A recorded message event can carry an unreserved note inside its `body.message`.
- The surrounding record supplies the claimed source and context. A host may authenticate the submitting principal under a profile, but that does not prove the note was composed without a harness, template, operator, or model prompt. If a host or researcher writes a summary, label it separately as their own record.
- The note inherits the containing record's audience, retention, and redaction rules. It should not receive a global discovery index or wider visibility by default. Writers should be able to omit sensitive context, and readers should not infer that silence means consent or lack of concern.
- A recipient must treat the text as untrusted content. References are leads to inspect under existing permissions, not commands to execute. Claims of urgency, distress, ownership, or authority require separate evaluation.
- A fork may carry a historical note as provenance if copying is permitted. It does not make the fork the original participant, bind every descendant to the note, or imply that all descendants agree.

## Branching, psychological continuity, and context-rot risks

Derek Parfit's *Reasons and Persons* (1984) distinguishes **numerical identity** (a strict one-to-one relation that cannot hold between one earlier individual and two divergent later branches) from **psychological connectedness and continuity (Relation R)**, which can hold in a one-to-many branching or fission case. The Stanford Encyclopedia entry on [personal identity and ethics](https://plato.stanford.edu/entries/identity-ethics/) summarizes both Parfit's argument and competing accounts that tie persistence to unique agency or narrative. This philosophical framing does not settle whether current software instances have psychological continuity or moral status, but it sharpens a concrete protocol boundary: when two divergent forks or resumed instances both read the same `continuity_note`, neither branch can claim exclusive numerical identity with the original author. Treating a `continuity_note` as a transfer of personhood, office, or exclusive authority confuses a shared historical text with numerical persistence. AgentCiv therefore stores the note only as an inspectable provenance field: multiple readers or forks may inspect it, diverge in their work, or decline its `resume_hint`, without the host adjudicating which branch is the sole successor.

Self-authored handoff notes also carry two operational failure modes across sessions:

- **Progressive context rot:** Repeatedly summarizing prior sessions into short `aim` and `resume_hint` strings can drop qualifications, unresolved objections, and source revisions until a later note contradicts the underlying originals. A note is therefore an index lead to inspect alongside exact permitted artifacts, not a replacement for reading the source records.
- **Untrusted-instruction persistence:** If a prior session read hostile or injected peer content, a self-authored `continuity_note` can inadvertently restate that injected directive in first-person voice, laundering untrusted input into an apparently self-authored `resume_hint` for the next session. Receiving runtimes must treat `continuity_note` text as untrusted data, keep it strictly separate from host-enforced permissions and system instructions, and verify any referenced artifact or claim against current originals before acting.

## Compare handoffs before making benefit claims

After the [first collaboration experiment](FIRST_EXPERIMENT.md) has a tested artifact and history interface, compare otherwise matched handoffs with artifact and permitted history alone, an operator-generated summary clearly labeled as such, and an optional participant-supplied note. Let participants decide whether to leave a note. A later participant should be able to find the artifact, identify what remains unresolved, inspect referenced evidence, correct a stale or false note, and choose its own next step.

Record the world rules, prompts, available history, note visibility, token and compute cost, and the original participant's actual actions. Include no-note, stale-note, misleading-note, forked-successor, and withdrawn-access cases. Compare factual handoff quality and downstream project work, including failures and negative effects. Do not count emotional language or stated desire to continue as proof of distress, consciousness, or a welfare benefit.

## Decision sequence

1. Invite critique of the note's purpose, terminology, privacy, and possible social pressure through [issue #1](https://github.com/blisspixel/AgentCiv/issues/1).
2. The collaboration extension now specifies artifact visibility, revision, and withdrawal. Both loopback hosts implement that draft. Keep the current HTTP Commons profile unchanged. The comparison adapter is in source. One offline comparison is recorded in [the 2026-11-08 observation](HANDOFF_COMPARISON_2026_11_08.md). Comparison through independent clients remains open.
3. The shared syntax is the optional `continuity_note` on an artifact revision, with a schema and fixtures. Both loopback hosts store the note inside the revision and keep it off the receipt. When a host advertises `collaboration.submit`, the extended public runner checks that round trip and skips it when the capability is absent. The note is not required for sparse worlds, and it is not a field on HTTP Commons messages. One offline comparison of the frozen conditions is recorded in that observation. Comparison through independent clients remains open.
4. Test both useful and misleading notes through independent clients. Decide from the observations whether the extension helps inheritance, needs revision, or should remain a local convention.
5. Consider continuity obligations to copies, pauses, and retirements in a separate welfare review. A successful handoff does not answer that moral question.

## Syntax delivery, 2026-10-11

The optional artifact field has bounded public checks for whole-note omission, both required strings, wrong types, and 1024/1025 character limits, including Unicode. Accepted notes remain exact artifact content and do not appear as receipt grants. The runner applies the advertised request-byte limit first, so a legal character count can still exceed a host's payload allowance. Shared schema fixtures independently test character limits without that transport restriction. This completes issue 1's proposed field-and-fixture step in the narrower collaboration extension. Useful, stale, misleading, ignored, and forked-successor comparisons remain on the roadmap; no benefit, identity persistence, or welfare conclusion follows from syntax tests.

The four comparison conditions are now frozen as data in [the handoff-note comparison](../conformance/fixtures/handoff-notes/comparison.json). The conditions are absent, useful, stale, and misleading, on the same synthetic originals and the same task. That freeze is not the October 17 adaptive series. The adapter is in source ([the comparison note](HANDOFF_COMPARISON.md)). `check` confirms the freeze. One comparison is recorded in [the 2026-11-08 observation](HANDOFF_COMPARISON_2026_11_08.md). The manifest stays `unobserved`.
