use super::*;

#[test]
fn an_environment_name_has_no_blank_equal_sign_or_control_character() {
    assert!(is_valid_env_name("S3LITE_ROOT_USER"));
    for invalid in ["", "A B", "A=B", "A\tB", "A\u{7}"] {
        assert!(!is_valid_env_name(invalid), "{invalid:?}");
    }
}

#[test]
fn the_export_prefix_is_removed_only_in_front_of_a_blank() {
    assert_eq!(trim_export_prefix("export A=1"), "A=1");
    assert_eq!(trim_export_prefix("export   A=1"), "A=1");
    assert_eq!(trim_export_prefix("exportA=1"), "exportA=1", "no blank: a name that starts with the word");
    assert_eq!(trim_export_prefix("export"), "export");
    assert_eq!(trim_export_prefix("A=1"), "A=1");
}

#[test]
fn a_line_of_an_environment_file_is_a_pair_a_comment_or_an_error() {
    let entry = pars_env_entry("  export  KEY = value  ").unwrap();
    assert_eq!((entry.key.as_str(), entry.value.as_str(), entry.skip), ("KEY", "value", false));
    assert_eq!(pars_env_entry("A=\"quoted value\"").unwrap().value, "quoted value");
    assert_eq!(pars_env_entry("A='single'").unwrap().value, "single");
    assert_eq!(pars_env_entry("A=\"unbalanced").unwrap().value, "\"unbalanced");
    assert_eq!(pars_env_entry("A=\"").unwrap().value, "\"", "a lone quote stays");
    assert_eq!(pars_env_entry("A=x=y").unwrap().value, "x=y", "only the first equal sign separates");
    assert!(pars_env_entry("").unwrap().skip && pars_env_entry("   ").unwrap().skip);
    assert!(pars_env_entry("# a comment").unwrap().skip);
    assert!(pars_env_entry("no equal sign").unwrap_err().to_string().contains("missing '='"));
    assert!(pars_env_entry("A B=1").unwrap_err().to_string().contains("invalid environment variable name"));
    assert!(pars_env_entry("A=a\0b").unwrap_err().to_string().contains("NUL"));
}

#[test]
fn an_environment_file_is_read_line_by_line() {
    let directory = std::env::temp_dir().join(format!("s3lite-app-envfile-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let good = directory.join("good.env");
    std::fs::write(&good, "# header\n\nexport A=1\nB = \"two words\"\n").unwrap();
    let pairs: Vec<(String, String)> = srv_environ_from_file(good.to_str().unwrap()).unwrap().into_iter().map(|entry| (entry.key, entry.value)).collect();
    assert_eq!(pairs, vec![("A".to_string(), "1".to_string()), ("B".to_string(), "two words".to_string())]);

    let bad = directory.join("bad.env");
    std::fs::write(&bad, "A=1\nbroken line\n").unwrap();
    let error = srv_environ_from_file(bad.to_str().unwrap()).unwrap_err().to_string();
    assert!(error.contains("bad.env:2:") && error.contains("missing '='"), "{error}");

    let unreadable = directory.join("binary.env");
    std::fs::write(&unreadable, [0xff, 0xfe, b'\n']).unwrap();
    let error = srv_environ_from_file(unreadable.to_str().unwrap()).unwrap_err().to_string();
    assert!(error.contains("binary.env"), "{error}");

    assert!(srv_environ_from_file(directory.join("missing.env").to_str().unwrap()).is_err());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn the_command_line_flags_select_the_output_mode_and_the_addresses() {
    let start = StartArgs { json: true, quiet: true, anonymous: true, address: ":9100".to_string(), admin_address: ":9101".to_string(), ..Default::default() };
    let mut ctxt = ServerCtxt::default();
    set_server_ctxt_addrs(&start, &mut ctxt);
    assert_eq!((ctxt.json, ctxt.quiet, ctxt.anonymous, ctxt.addr.as_str(), ctxt.admin_addr.as_str()), (true, true, true, ":9100", ":9101"));
}

#[test]
fn the_memory_limit_is_the_flag_capped_by_the_available_memory() {
    // the available memory changes from one reading to the next: the limits are compared with bounds
    let mut ctxt = ServerCtxt::default();
    set_server_ctxt_mem_limit(&StartArgs::default(), &mut ctxt).unwrap();
    assert!(ctxt.mem_limit > 0, "without a flag the whole memory is the limit");

    set_server_ctxt_mem_limit(&StartArgs { memlimit: Some("1KiB".to_string()), ..Default::default() }, &mut ctxt).unwrap();
    assert_eq!(ctxt.mem_limit, 1024);

    set_server_ctxt_mem_limit(&StartArgs { memlimit: Some("1PiB".to_string()), ..Default::default() }, &mut ctxt).unwrap();
    assert!(ctxt.mem_limit < 1 << 50, "a limit above the memory is capped to it: {}", ctxt.mem_limit);

    assert!(set_server_ctxt_mem_limit(&StartArgs { memlimit: Some("lots".to_string()), ..Default::default() }, &mut ctxt).is_err());
}

#[test]
fn the_server_context_takes_the_flags_the_files_and_the_arguments() {
    let directory = std::env::temp_dir().join(format!("s3lite-app-ctxt-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let xml = directory.join("crossdomain.xml");
    std::fs::write(&xml, "<cross-domain-policy/>").unwrap();
    let drives = directory.join("drive");
    let start = StartArgs {
        crossdomain_xml: xml.to_string_lossy().to_string(),
        no_compat: true,
        config_dir: Some("/etc/s3lite".to_string()),
        certs_dir: Some("/etc/s3lite/certs".to_string()),
        interface: "eth0".to_string(),
        conn_user_timeout: Duration::from_secs(1),
        idle_timeout: Duration::from_secs(2),
        read_header_timeout: Duration::from_secs(3),
        send_buf_size: 4096,
        recv_buf_size: 8192,
        dirs: vec![drives.to_string_lossy().to_string()],
        ..Default::default()
    };
    let mut ctxt = ServerCtxt::default();
    build_server_ctxt(&start, &mut ctxt).unwrap();
    assert_eq!(ctxt.cross_domain_xml, "<cross-domain-policy/>");
    assert!(!ctxt.strict_s3_compat);
    assert_eq!((ctxt.config_dir.as_str(), ctxt.config_dir_set, ctxt.certs_dir.as_str(), ctxt.certs_dir_set), ("/etc/s3lite", true, "/etc/s3lite/certs", true));
    assert_eq!((ctxt.interface.as_str(), ctxt.send_buf_size, ctxt.recv_buf_size), ("eth0", 4096, 8192));
    assert_eq!((ctxt.user_timeout, ctxt.idle_timeout, ctxt.read_header_timeout), (Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(3)));

    let missing = StartArgs { crossdomain_xml: directory.join("missing.xml").to_string_lossy().to_string(), ..start };
    assert!(build_server_ctxt(&missing, &mut ServerCtxt::default()).is_err());
    std::fs::remove_dir_all(&directory).unwrap();
}
