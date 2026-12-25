# Archive retelling and partner nickname studies (#616, #617)

Pure CPU-only deterministic study harnesses supporting the local study register (#612).

## Contents

- `partner_nickname_study.py` (#616): enumerates 432 cases across 12 fictional maps comparing `global_glossary`, `pair_scoped_glossary`, and `explicit_map_ref`, plus community ratification and subsequent nickname-change controls.
- `tradition_retelling_study.py` (#617): enumerates 288 festival collection runs and 864 queries comparing `lexical_tf`, `one_per_origin`, and `fixed_seeded_shuffle` with 24 leave-one-festival-out contrasts and independent-origin preservation control.

## Verification

```sh
python -m coverage run --source=examples/archive-studies -m unittest examples/archive-studies/test_archive_studies.py -v
python -m coverage report --include="examples/archive-studies/*.py" --fail-under=80
python -m mypy
```
