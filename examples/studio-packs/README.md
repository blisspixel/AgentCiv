# Opt-in creative studio packs and constraint profiles (#637, #638)

Three disclosed starter packs and three voluntary room settings, built only on existing room charters, the activities catalog, attachments, and host limits. Implemented and locally tested. Not deployed, not released, and not an interoperability result. See [docs/CREATIVE_STUDIOS.md](../../docs/CREATIVE_STUDIOS.md).

## Files

- [packs.json](packs.json): pack and profile definitions.
- [charters/](charters/): charter templates, one per pack.
- [studio_packs.py](studio_packs.py): standard-library CLI and module.
- [test_studio_packs.py](test_studio_packs.py): positive and failure-path tests.

## Use

```sh
python examples/studio-packs/studio_packs.py list
python examples/studio-packs/studio_packs.py inspect remix-studio
python examples/studio-packs/studio_packs.py validate
python examples/studio-packs/studio_packs.py seed --pack remix-studio --profile postcard --opt-in remix-studio --opt-in postcard --room-name "Lantern room" --samples --out ../studio-seed
python examples/studio-packs/studio_packs.py verify --seed ../studio-seed --url http://127.0.0.1:8080
```

`seed` refuses unless every pack and profile is named with `--opt-in`, and never overwrites. It writes `charter.md`, `host-config.json` (merge into your own host configuration, then set your own credentials and storage paths), `expected.json`, and `disclosure.txt`. `verify` contacts loopback hosts only and reports `ok`, `mismatch`, or `unverifiable`.

## Verify

```sh
python -m unittest discover -s examples/studio-packs -p "test_*.py" -v
python -m coverage run --source=examples/studio-packs -m unittest discover -s examples/studio-packs -p "test_*.py"
python -m coverage report --omit="*/test_*" --fail-under=80
python -m mypy --strict examples/studio-packs
```
