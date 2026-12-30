"""Re-seal a report after editing it.

The digest is the one the report itself documents: drop ``fingerprint``, dump the
rest with sorted keys and no spaces, sha256 it, prefix ``sha256:``. Reproducing
it here means the evidence can tell "incoherent" apart from "edited" — the two
answers ``verify`` gives for different reasons.
"""

import hashlib
import json
import sys


def main() -> int:
    path, edit, argument = sys.argv[1], sys.argv[2], sys.argv[3]
    with open(path, encoding="utf-8") as stream:
        document = json.load(stream)
    if edit == "total+n":
        document["summary"]["total"] += int(argument)
    elif edit == "window":
        document["window_minutes"] = int(argument)
    elif edit == "pending":
        document["summary"]["pending"] = int(argument)
    elif edit == "bodily":
        document["summary"]["total"] += int(argument)
    else:
        raise SystemExit(f"unknown edit {edit!r}")
    sealed_edit = edit != "bodily"
    original = document.pop("fingerprint", None)
    canonical = json.dumps(
        document, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode()
    if sealed_edit:
        document["fingerprint"] = "sha256:" + hashlib.sha256(canonical).hexdigest()
    elif original is not None:
        # The edit that is not re-sealed keeps the claim it arrived with, which is
        # what an editor or a copied field does: the body moves, the digest stays.
        document["fingerprint"] = original
    with open(path, "w", encoding="utf-8", newline="\n") as stream:
        json.dump(document, stream, indent=2, ensure_ascii=False)
        stream.write("\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
