"""Edit one member of a report and re-seal it.

The digest is the one the report itself documents: drop ``fingerprint``, dump the
rest with sorted keys and no spaces, sha256 it, prefix ``sha256:``. Reproducing
it here is what separates "incoherent" from "edited": both are answers ``verify``
gives for different reasons, and only the re-sealed file is the first one.

Every edit below moves a member of the document, never the document's own claim
about itself, so the digest stays correct while the keys stop agreeing.
"""

import hashlib
import json
import sys


def main() -> int:
    path, edit = sys.argv[1], sys.argv[2]
    arguments = sys.argv[3:]
    with open(path, encoding="utf-8") as stream:
        document = json.load(stream)
    if edit == "record-id":
        index, source = (int(value) for value in arguments)
        document["records"][index - 1]["id"] = document["records"][source - 1]["id"]
    elif edit == "orphan-of-record":
        # A second orphan that claims the hash a record already carries. The hash
        # is written above or as it stands, so the same rule is asked twice.
        index = int(arguments[0])
        record = document["records"][index - 1]
        hash_ = record["tx_hash"]
        if len(arguments) > 1 and arguments[1] == "upper":
            hash_ = hash_[:2] + hash_[2:].upper()
        document["orphans"].append(
            {
                "tx_hash": hash_,
                "block_number": record["block_number"],
                "from": record["payer"],
                "to": document["receiver"],
                "amount_atomic": record["amount_atomic"],
            }
        )
        document["summary"]["orphans"] = len(document["orphans"])
    elif edit == "orphan-clone":
        # The second log of one transaction: the same hash, a distinct transfer.
        index = int(arguments[0])
        orphan = dict(document["orphans"][index - 1])
        orphan["from"] = "0x9999999999999999999999999999999999999998"
        document["orphans"].append(orphan)
        document["summary"]["orphans"] = len(document["orphans"])
    elif edit == "control":
        document["window_minutes"] = int(arguments[0])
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
