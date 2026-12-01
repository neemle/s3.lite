use super::{
    DEFAULT_MY_SQLKVS, DEFAULT_NATSKVS, DEFAULT_POSTGRES_KVS, TargetEnv, get_notify_nats,
    mysql_args_from, psql_args_from,
};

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

#[test]
fn mysql_connection_limits_must_fit_the_target_setting() {
    let mut kvs = DEFAULT_MY_SQLKVS.clone();
    kvs.set("dsn_string", "archive@tcp(mysql.example:3306)/events");
    kvs.set("table", "events");
    for limit in ["4294967296", "-4294967296"] {
        kvs.set("max_open_connections", limit);
        assert!(mysql_args_from(&TargetEnv::new("unit-mysql-limit", &kvs)).is_err(), "{limit}");
    }
    kvs.set("max_open_connections", "12");
    let args = mysql_args_from(&TargetEnv::new("unit-mysql-limit", &kvs)).unwrap();
    assert_eq!(args.max_open_connections, 12);
}

#[test]
fn postgres_connection_limits_must_fit_the_target_setting() {
    let mut kvs = DEFAULT_POSTGRES_KVS.clone();
    kvs.set("connection_string", "host=postgres.example dbname=events");
    kvs.set("table", "events");
    for limit in ["4294967296", "-4294967296"] {
        kvs.set("max_open_connections", limit);
        assert!(psql_args_from(&TargetEnv::new("unit-postgres-limit", &kvs)).is_err(), "{limit}");
    }
    kvs.set("max_open_connections", "12");
    let args = psql_args_from(&TargetEnv::new("unit-postgres-limit", &kvs)).unwrap();
    assert_eq!(args.max_open_connections, 12);
}
