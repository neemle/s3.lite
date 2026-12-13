"""The differences the bed accepts when one server reads what the other wrote, and why. Every other difference fails the bed.

Each entry names who reads (`reader`: the kind of the server that looks), in which looks (`labels`), what differs (`path`, a
regular expression over the whole path of the observation) and the reason. The reasons are recorded on the DOS-199 item of the board. Adding to it is a decision about compatibility, not about the bed."""
import re

ABSENT = "<absent>"
NOT_FOUND = "not found"


def is_(expected):
    return lambda value: value == expected


def anything_but_absent(value):
    return value != ABSENT and value is not None


def access_denied(value):
    return isinstance(value, str) and value.startswith("error: ") and "Access Denied" in value


def not_found_404(value):
    return isinstance(value, str) and (value == "404" or value.endswith("/404"))


def disabled(value):
    return value == "disabled" or (isinstance(value, (list, tuple)) and list(value)[:1] == ["disabled"])


# `before` and `after` say what the two looks hold at the path (the first is the older look, the second the one that differs); a
# difference whose values are not those is not accepted, a server error for instance. `either_way` entries are the ones where
# the order of the looks depends on which server wrote first: the two values are the same two whichever side holds which.
KNOWN = [
    {
        "reader": "original",
        "labels": ("4-handback", "5-again"),
        "path": r"/admin/svc/SVCDOOMED[AB]001",
        "either_way": True,
        "before": is_(NOT_FOUND),
        "after": access_denied,
        "why": "DOS-273: a service account this server deleted is written as a deletion tombstone the way this server writes it; "
               "the original answers 'access denied' for it",
    },
    {
        "reader": "original",
        "labels": ("4-handback", "5-again"),
        "path": r"/admin/user/doomed-[ab]",
        "either_way": True,
        "before": is_(NOT_FOUND),
        "after": disabled,
        "why": "DOS-273: a user this server deleted is written as a deletion tombstone the way this server writes it; the "
               "original keeps reading it as a disabled user",
    },
    {
        "reader": "original",
        "labels": ("4-handback", "5-again"),
        "path": r"/admin/users/(SVCDOOMED[AB]001|doomed-[ab])",
        "either_way": True,
        "before": is_(ABSENT),
        "after": is_(None),
        "why": "DOS-273: the listing of the original shows the tombstone of a deleted user or service account",
    },
    {
        "reader": "original",
        "labels": ("2-takeover",),
        "path": r"/buckets/cfg/settings/cors/CORSRules",
        "before": anything_but_absent,
        "after": is_(ABSENT),
        "why": "the original has no bucket CORS document: the one this server wrote stays on the volume and the original "
               "does not read it",
    },
    {
        "reader": "original",
        "labels": ("2-takeover",),
        "path": r"/buckets/cfg/settings/cors/error",
        "before": is_(ABSENT),
        "after": not_found_404,
        "why": "the original answers that the bucket has no CORS configuration (404) for the document it does not read",
    },
]


def values_fit(entry, before, after):
    if entry["before"](before) and entry["after"](after):
        return True
    return entry.get("either_way", False) and entry["before"](after) and entry["after"](before)


def is_known(reader, label, path, before, after):
    """the entry that accepts the difference at `path` (`before` in the look of the writer, `after` in the one of the reader) seen
    by the server of kind `reader` in the look `label`, or None"""
    for entry in KNOWN:
        if entry["reader"] == reader and label in entry["labels"] and re.fullmatch(entry["path"], path) and values_fit(entry, before, after):
            return entry
    return None


def unexpected(reader, label, differences):
    """the (path, left, right) differences that no entry accepts"""
    return [d for d in differences if is_known(reader, label, *d) is None]
