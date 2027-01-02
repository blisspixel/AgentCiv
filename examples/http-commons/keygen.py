"""Create a new signing key offline and print only its public summary."""

from __future__ import annotations

import argparse
import base64
import json
import os
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path

import sign_request as signer


def keygen(out: Path, alg: str = signer.RECOMMENDED_ALG) -> dict[str, object]:
    if os.path.lexists(out):
        raise signer.SigningError("output_exists")
    key = signer.generate_key(alg)
    public = {
        "key_file_version": signer.KEY_FILE_VERSION,
        "alg": key.alg,
        "key_id": key.key_id,
        "pubkey_b64": base64.b64encode(key.public_key).decode("ascii"),
        "created_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    document = {**public, "private_key_b64": base64.b64encode(key.private_key).decode("ascii")}
    staging: Path | None = None
    try:
        # Close before linking on Windows. The link also refuses a racing writer.
        with tempfile.NamedTemporaryFile(dir=out.parent, delete=False) as handle:
            staging = Path(handle.name)
            if sys.platform != "win32" and os.name == "posix":
                os.fchmod(handle.fileno(), 0o600)
            handle.write((json.dumps(document) + "\n").encode("ascii"))
            handle.flush()
            os.fsync(handle.fileno())
        os.link(staging, out)
    except FileExistsError as error:
        raise signer.SigningError("output_exists") from error
    except OSError as error:
        raise signer.SigningError("output_unwritable") from error
    finally:
        if staging is not None:
            staging.unlink(missing_ok=True)
    return {
        **public,
        "key_file": str(out),
        "key_file_permissions": "unix_mode_0600" if os.name == "posix" else "inherited_from_directory_not_checked",
        "private_key_printed": False,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--alg", choices=signer.REQUEST_ALGS, default=signer.RECOMMENDED_ALG)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    try:
        report = keygen(args.out, args.alg)
    except signer.SigningError as error:
        print(error.code, file=sys.stderr)
        return 1
    except OSError:
        print("output_unwritable", file=sys.stderr)
        return 1
    print(json.dumps(report))
    return 0


if __name__ == "__main__":
    sys.exit(main())
