use super::Config;

#[test]
fn escaped_semicolons_stay_inside_user_and_group_search_bases() {
    let mut config = Config {
        enabled: true,
        server_addr: "directory.example:636".into(),
        lookup_bind_dn: "cn=lookup,dc=example,dc=net".into(),
        user_dn_search_base_dist_name: r"ou=Research\;Planning,dc=example,dc=net;ou=Partners,dc=example,dc=net".into(),
        user_dn_search_filter: "(uid=%s)".into(),
        group_search_base_dist_name: r"ou=Legal\;Compliance,dc=example,dc=net;ou=Teams,dc=example,dc=net".into(),
        group_search_filter: "(member=%d)".into(),
        ..Default::default()
    };

    let result = config.validate_offline();

    assert!(result.is_ok(), "{}", result.format_error());
    let users = config.get_user_dn_search_base_dist_names();
    assert_eq!(users.len(), 2);
    assert_eq!(users[0].parsed.rd_ns[0].attributes[0].value, "Research;Planning");
    assert_eq!(users[1].parsed.rd_ns[0].attributes[0].value, "Partners");
    let groups = config.get_group_search_base_dist_names();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].parsed.rd_ns[0].attributes[0].value, "Legal;Compliance");
    assert_eq!(groups[1].parsed.rd_ns[0].attributes[0].value, "Teams");
}

#[test]
fn configured_base_list_keeps_an_escaped_space_at_a_dn_boundary() {
    let mut config = Config {
        enabled: true,
        server_addr: "directory.example:636".into(),
        lookup_bind_dn: "cn=lookup,dc=example,dc=net".into(),
        user_dn_search_base_dist_name: r"ou=Archive\ ;ou=People".into(),
        user_dn_search_filter: "(uid=%s)".into(),
        ..Default::default()
    };

    let result = config.validate_offline();

    assert!(result.is_ok(), "{}", result.format_error());
    let bases = config.get_user_dn_search_base_dist_names();
    assert_eq!(bases.len(), 2);
    assert_eq!(bases[0].parsed.rd_ns[0].attributes[0].value, "Archive ");
    assert_eq!(bases[1].parsed.rd_ns[0].attributes[0].value, "People");
}
