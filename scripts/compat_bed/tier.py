"""The remote tier of the bed: the accounts of the helper server that a tier edit switches to, so that every edit
changes the stored configuration, and the check of the stored record (config/tier-config.bin)."""
import records

TIER = "BEDTIER"
FIRST_ACCOUNT = ("bedroot", "bedrootsecret1")  # the one the tier is added with
ACCOUNTS = {"a": ("BEDTIERKEYA001", "bed-tier-secret-a-001"), "b": ("BEDTIERKEYB001", "bed-tier-secret-b-001")}
TURNS = ("1-write", "3-continue", "4-handback")  # after the add, the second writer's edit and the first writer's edit


def add_accounts(admin):
    """on the helper server, which holds the bucket of the tier"""
    for access, secret in ACCOUNTS.values():
        admin.svc_add(FIRST_ACCOUNT[0], access, secret)


def stored(drives, account, kms_key):
    """(what both writers have to store, what is wrong with it) of the tier configuration after `account` was set"""
    record = records.read(drives, records.TIER_CONFIG)
    if record is None or "error" in record:
        return None, ["no readable %s: %s" % (records.TIER_CONFIG, record)]
    try:
        out = records.comparable(record, records.TIER_CONFIG, kms_key)
    except Exception as e:  # noqa: BLE001
        return None, ["%s does not decrypt: %r" % (records.TIER_CONFIG, e)]
    if out["sealed"] != bool(kms_key):
        return out, ["sealed is %s on a deployment %s a KMS" % (out["sealed"], "with" if kms_key else "without")]
    plain = bytes.fromhex(out["hex"])
    absent = [part for part in account if part.encode() not in plain]
    return out, ["the stored tier configuration does not hold %s" % part for part in absent]


def compare_writers(layout, written):
    """1 when the record of a turn is missing for a writer or differs between them; written[writer][turn]"""
    return records.compare_writers(layout, TURNS, written)
