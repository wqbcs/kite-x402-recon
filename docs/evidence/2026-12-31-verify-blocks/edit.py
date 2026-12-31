"""Edit one member of a report and re-seal it.

The digest is the one the report itself documents: drop ``fingerprint``, dump the
rest with sorted keys and no spaces, sha256 it, prefix ``sha256:``. Reproducing
it here is what separates "incoherent" from "edited": both are answers ``verify``
gives for different reasons, and only the re-sealed file is the first one.

Every edit below moves a member of the document, never the document's own claim
about itself, so the digest stays correct while the numbers stop agreeing.
"""

import hashlib
import json
import sys


def main() -> int:
    path, edit = sys.argv[1], sys.argv[2]
    arguments = [int(value) for value in sys.argv[3:]]
    with open(path, encoding="utf-8") as stream:
        document = json.load(stream)
    if edit == "record-block":
        index, block = arguments
        document["records"][index - 1]["block_number"] = block
    elif edit == "confirmations":
        index, claimed = arguments
        document["records"][index - 1]["confirmations"] = claimed
    elif edit == "orphan-block":
        index, block = arguments
        document["orphans"][index - 1]["block_number"] = block
    elif edit == "tip":
        document["chain_tip"] = arguments[0]
    elif edit == "control":
        document["window_minutes"] = arguments[0]
    else:
        raise SystemExit(f"unknown edit {edit!r}")
    document.pop("fingerprint", None)
    canonical = json.dumps(
        document, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode()
    document["fingerprint"] = "sha256:" + hashlib.sha256(canonical).hexdigest()
    with open(path, "w", encoding="utf-8", newline="\n") as stream:
        json.dump(document, stream, indent=2, ensure_ascii=False)
        stream.write("\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
