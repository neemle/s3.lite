use super::{DEFAULT_NATSKVS, get_notify_nats};

#[test]
fn configured_nats_ping_accepts_durations_and_legacy_nanoseconds() {
    let id = "unit-ping-interval";
    for (setting, nanos) in [
        ("25s", 25_000_000_000),
        ("1d2h", 93_600_000_000_000),
        ("25000000000", 25_000_000_000),
    ] {
        let mut kvs = DEFAULT_NATSKVS.clone();
        kvs.set("enable", "on");
        kvs.set("address", "broker.example:4222");
        kvs.set("subject", "objects.created");
        kvs.set("ping_interval", setting);
        let args = get_notify_nats(&[(id.to_owned(), kvs)].into(), None).unwrap();

        assert_eq!(args[id].ping_interval, nanos, "{setting}");
    }
}
