use super::*;

fn planned(conn_string: &str) -> (SslMode, ServerCheck, Option<String>) {
    let plan = dial_plan(conn_string).unwrap();
    (plan.config.get_ssl_mode(), plan.check, plan.root_cert)
}

#[test]
fn each_sslmode_decides_the_encryption_and_the_certificate_check() {
    for (settings, mode, check) in [
        ("", SslMode::Require, ServerCheck::Nothing),
        ("sslmode=''", SslMode::Require, ServerCheck::Nothing),
        ("sslmode=disable", SslMode::Disable, ServerCheck::Nothing),
        ("sslmode=prefer", SslMode::Prefer, ServerCheck::Nothing),
        ("sslmode=require", SslMode::Require, ServerCheck::Nothing),
        ("sslmode=verify-ca", SslMode::Require, ServerCheck::Issuer),
        ("sslmode = 'verify-full'", SslMode::Require, ServerCheck::IssuerAndName),
    ] {
        let (planned_mode, planned_check, root_cert) = planned(&format!("host=pg.example {settings}"));

        assert_eq!((planned_mode, planned_check, root_cert), (mode, check, None), "{settings}");
    }
}

#[test]
fn a_root_certificate_makes_require_check_the_issuer() {
    let (mode, check, root_cert) = planned(r"host=pg.example sslmode=require sslrootcert='/certs/it\'s ca.pem'");

    assert_eq!((mode, check), (SslMode::Require, ServerCheck::Issuer));
    assert_eq!(root_cert.as_deref(), Some("/certs/it's ca.pem"));
}

#[test]
fn the_other_parameters_reach_the_driver_as_they_were_written() {
    let plan = dial_plan(r"host=pg.example  sslmode=disable password='a b\' c' dbname=ev\ ents user = archive").unwrap();

    assert_eq!(plan.config.get_password(), Some(&b"a b' c"[..]));
    assert_eq!(plan.config.get_dbname(), Some("ev ents"));
    assert_eq!(plan.config.get_user(), Some("archive"));
}

#[test]
fn a_quote_inside_a_bare_value_is_part_of_it() {
    let plan = dial_plan("host=pg.example password=o'brien").unwrap();

    assert_eq!(plan.config.get_password(), Some(&b"o'brien"[..]));
}

#[test]
fn the_settings_of_a_url_are_read_from_its_query() {
    let plan = dial_plan(
        "postgres://archive:why?@pg.example/events?sslmode=verify-full&application_name=s3&sslrootcert=%2Fca.pem",
    )
    .unwrap();

    assert_eq!(plan.check, ServerCheck::IssuerAndName);
    assert_eq!(plan.root_cert.as_deref(), Some("/ca.pem"));
    assert_eq!(plan.config.get_password(), Some(&b"why?"[..]));
    assert_eq!(plan.config.get_application_name(), Some("s3"));
}

#[test]
fn a_url_without_other_parameters_keeps_none() {
    assert_eq!(planned("postgresql://pg.example/events?sslmode=disable").0, SslMode::Disable);
    assert_eq!(planned("postgresql://pg.example/events").0, SslMode::Require);
}

#[test]
fn a_local_socket_is_not_encrypted() {
    assert_eq!(planned("host=/var/run/postgresql sslmode=verify-full").0, SslMode::Disable);
}

#[test]
fn an_address_without_a_host_name_names_itself() {
    let plan = dial_plan("hostaddr=127.0.0.1 dbname=events").unwrap();

    assert_eq!(plan.config.get_hosts(), [Host::Tcp("127.0.0.1".to_string())]);
}

#[test]
fn what_cannot_be_honoured_is_refused() {
    for (conn_string, complaint) in [
        ("host=pg.example sslmode=allow", "unsupported sslmode `allow`"),
        ("host=pg.example password='open", "invalid connection string"),
        (r"host=pg.example password=end\", "invalid connection string"),
        ("host", "invalid connection string"),
        ("host=pg.example sslcert=/client.pem", "unknown option"),
    ] {
        let refusal = dial_plan(conn_string).err().unwrap();

        assert!(format!("{refusal:#}").contains(complaint), "{conn_string}: {refusal:#}");
    }
}
