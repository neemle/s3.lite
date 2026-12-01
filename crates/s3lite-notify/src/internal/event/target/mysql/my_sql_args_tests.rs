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
