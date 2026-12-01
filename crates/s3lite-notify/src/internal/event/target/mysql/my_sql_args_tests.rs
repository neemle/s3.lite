use super::MySQLArgs;

#[test]
fn mysql_rejects_configuration_with_out_of_range_ports() {
    let mut args = MySQLArgs {
        enable: true,
        table: "events".into(),
        database: "objects".into(),
        port: "3306".into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();

    for port in ["-1", "65536"] {
        args.port = port.into();
        assert_eq!(args.ensure_valid().unwrap_err().to_string(), "invalid port");
    }
}

#[test]
fn enabled_mysql_settings_require_the_table_database_and_port() {
    assert!(MySQLArgs::default().ensure_valid().is_ok());
    let mut args = MySQLArgs { enable: true, ..Default::default() };
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "table unspecified");

    args.table = "events".into();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "unspecified port");

    args.port = "3306".into();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "database unspecified");
    args.database = "objects".into();
    args.queue_dir = "queue/objects".into();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");

    args.queue_dir.clear();
    args.max_open_connections = -1;
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "maxOpenConnections cannot be less than zero");
}
