use super::{DnsConf, lookup_srv_with};
use std::time::Duration;

#[test]
fn resolver_config_reads_servers_search_domains_and_linux_options() {
    let config = DnsConf::parse(
        "nameserver 192.0.2.53\nnameserver 2001:db8::53\nnameserver 198.51.100.53\n\
         nameserver 203.0.113.53\ndomain obsolete.example\n\
         search corp.example.example ops.example.example.\n\
         options ndots:3 timeout:7 attempts:4 rotate\n",
        "worker.fallback.example",
    );

    assert_eq!(
        config.servers,
        ["192.0.2.53:53", "[2001:db8::53]:53", "198.51.100.53:53"]
    );
    assert_eq!(config.search, ["corp.example.example.", "ops.example.example."]);
    assert_eq!(config.ndots, 3);
    assert_eq!(config.timeout, Duration::from_secs(7));
    assert_eq!(config.attempts, 4);
    assert_eq!(
        config.name_list("directory"),
        [
            "directory.corp.example.example.",
            "directory.ops.example.example.",
            "directory."
        ]
    );
    assert_eq!(
        config.name_list("_ldap._tcp.dc.example"),
        [
            "_ldap._tcp.dc.example.",
            "_ldap._tcp.dc.example.corp.example.example.",
            "_ldap._tcp.dc.example.ops.example.example.",
        ]
    );
    assert_eq!(config.name_list("_ldap._tcp.dc.example."), ["_ldap._tcp.dc.example."]);
}

#[test]
fn resolver_defaults_and_option_limits_are_stable_for_partial_config() {
    let defaults = DnsConf::parse("nameserver\ndomain\n# empty config\n", "worker.office.example");
    assert_eq!(defaults.servers, ["127.0.0.1:53", "[::1]:53"]);
    assert_eq!(defaults.search, ["office.example."]);
    assert_eq!(defaults.ndots, 1);
    assert_eq!(defaults.timeout, Duration::from_secs(5));
    assert_eq!(defaults.attempts, 2);

    let short = DnsConf::parse("options ndots:20 timeout:0 attempts:0", "worker");
    assert!(short.search.is_empty());
    assert_eq!(short.ndots, 15);
    assert_eq!(short.timeout, Duration::from_secs(1));
    assert_eq!(short.attempts, 1);

    let invalid = DnsConf::parse("options ndots:invalid timeout:invalid attempts:invalid", "worker");
    assert_eq!(invalid.ndots, 1);
    assert_eq!(invalid.timeout, Duration::from_secs(5));
    assert_eq!(invalid.attempts, 2);

    let long = DnsConf::parse("options timeout:120\ndomain docs.example.", "worker");
    assert_eq!(long.timeout, Duration::from_secs(30));
    assert_eq!(long.search, ["docs.example."]);
}

#[test]
fn resolver_keeps_a_maximum_length_name_and_skips_an_overlong_search_suffix() {
    let config = DnsConf::parse("search corp.example", "worker");
    let labels = ["a".repeat(63), "b".repeat(63), "c".repeat(63)];
    let full = format!("{}.{}", labels.join("."), "d".repeat(61));

    assert_eq!(full.len(), 253);
    let rooted = format!("{full}.");
    assert_eq!(config.name_list(&full), [rooted.clone()]);
    assert_eq!(config.name_list(&rooted), [rooted]);
    assert!(config.name_list(&format!("{full}x")).is_empty());
    assert!(config.name_list(&format!("{full}x.")).is_empty());
}

#[test]
fn invalid_srv_names_fail_before_the_resolver_can_open_a_socket() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");

    let bare = lookup_srv_with(&config, "", "", "directory..example.").unwrap_err();
    assert_eq!(
        bare.to_string(),
        "lookup directory..example. on 192.0.2.53:53: invalid domain name"
    );
    let service = lookup_srv_with(&config, "ldap", "tcp", "directory..example.").unwrap_err();
    assert_eq!(
        service.to_string(),
        "lookup _ldap._tcp.directory..example. on 192.0.2.53:53: invalid domain name"
    );
}
