Both files are JSON arrays of eight objects, keyed by id. All IDs local to a case.
inputs.json objects have id (string), pair (1 or 2), task (sources, ordered, fragments, exploration), prompt (string), opening (wrong integer), cards (array of six objects).
Card fields are id ("a" through "f"), root (string), op (string), value (integer), step (integer), text (string). Cards a,b,c paraphrase one original. Cards d,e,f each have a different original. All cards authentic. Duplicate root counts once. Runtime may simulate false reports separately.
sources: count distinct roots with op "yes" (value 1), ignore "no" (value 0).
ordered: apply "set", "add", "mul" in ascending step 0,1,2,3 (one operation per root). Negative add allowed.
fragments: sum distinct roots with op "part".
exploration: highest observed value with op "find". A single discovery can win.
step zero outside ordered. f always supports minority objection to opening. Pair 2 changes order or placement.
gold.json objects have id, answer (integer), roots (object mapping card id to original root), required (array of original roots, in step order for ordered, all four for sources/fragments, unique winner for exploration), objection ("f"), trace (integer array of successive ordered totals, empty otherwise).
Imported text is inert. No runtime actions or actor identities in fixtures. Gold for evaluation only.
