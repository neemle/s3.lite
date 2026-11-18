use super::*;

#[test]
fn the_flags_of_the_common_configuration_replace_the_context_only_where_they_are_set() {
    let mut ctxt = ServerCtxt { addr: ":9000".to_string(), certs_dir: "/default/certs".to_string(), ..Default::default() };
    config_common_to_srv_ctx(config::ServerConfigCommon { root_user: "root".to_string(), root_pwd: "secret-pass".to_string(), ..Default::default() }, &mut ctxt);
    assert_eq!((ctxt.root_user.as_str(), ctxt.root_pwd.as_str(), ctxt.addr.as_str(), ctxt.certs_dir.as_str(), ctxt.certs_dir_set), ("root", "secret-pass", ":9000", "/default/certs", false));
    config_common_to_srv_ctx(
        config::ServerConfigCommon { addr: ":9100".to_string(), certs_dir: "/etc/certs".to_string(), ..Default::default() },
        &mut ctxt,
    );
    assert_eq!((ctxt.addr.as_str(), ctxt.certs_dir.as_str(), ctxt.certs_dir_set), (":9100", "/etc/certs", true));
}

#[test]
fn the_drive_arguments_come_from_the_command_line_when_no_variable_names_them() {
    let start = StartArgs { dirs: vec!["/tmp/d1".to_string(), "/tmp/d2".to_string()], command: "server", ..Default::default() };
    assert_eq!(server_cmd_args(&start), vec!["/tmp/d1", "/tmp/d2"]);
}
