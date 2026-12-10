"""The differences the bed accepts when one server reads what the other wrote, and why. Every other difference fails the bed.

Each entry names who reads (`reader`: the kind of the server that looks), in which looks (`labels`), what differs (`path`, a
regular expression over the whole path of the observation) and the reason. The list is also in docs/vendor-compat-cutover.md,
section "What the compatibility bed accepts". Adding to it is a decision about compatibility, not about the bed."""
import re

DOOMED = r"/admin/(svc/SVCDOOMED[AB]001|user/doomed-[ab]|users/SVCDOOMED[AB]001|users/doomed-[ab])"

KNOWN = [
    {
        "reader": "original",
        "labels": ("4-handback", "5-again"),
        "path": DOOMED,
        "why": "DOS-273: a user or service account this server deleted is written as a deletion tombstone the way this server "
               "writes it; the original keeps reading it as a disabled user (a service account answers 'access denied')",
    },
    {
        "reader": "original",
        "labels": ("2-takeover",),
        "path": r"/buckets/cfg/settings/cors/(CORSRules|error)",
        "why": "the original has no bucket CORS document: the one this server wrote stays on the volume and the original "
               "does not read it",
    },
]


def is_known(reader, label, path):
    """the entry that accepts a difference at `path` seen by the server of kind `reader` in the look `label`, or None"""
    for entry in KNOWN:
        if entry["reader"] == reader and label in entry["labels"] and re.fullmatch(entry["path"], path):
            return entry
    return None


def unexpected(reader, label, differences):
    """the (path, left, right) differences that no entry accepts"""
    return [d for d in differences if is_known(reader, label, d[0]) is None]
