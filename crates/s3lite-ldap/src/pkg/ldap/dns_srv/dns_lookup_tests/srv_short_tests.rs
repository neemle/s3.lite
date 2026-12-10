use super::*;

#[test]
fn srv_lookup_moves_to_the_next_server_and_search_candidate() {
    let config = DnsConf::parse(
        "nameserver 192.0.2.53\nnameserver 198.51.100.53\n\
         search corp.example\noptions ndots:3 timeout:7 attempts:1",
        "worker",
    );
    let calls = RefCell::new(Vec::new());
    let transport = Script(|protocol, address: SocketAddr, timeout, query: &[u8]| {
        assert_eq!(protocol, Protocol::Udp);
        assert_eq!(timeout, Duration::from_secs(7));
        let (candidate, _) = read_name(query, 12).unwrap();
        calls.borrow_mut().push((address, candidate.clone()));
        if candidate == "_ldap._tcp.directory.corp.example." {
            let status = if address.ip().to_string() == "192.0.2.53" { 2 } else { 3 };
            return Ok(response(query, 0, status, &[]));
        }
        Ok(response(
            query,
            0,
            0,
            &[(20, 1636, "standby.example."), (10, 636, "primary.example.")],
        ))
    });

    let (owner, records) = lookup_srv_with_transport(&config, "ldap", "tcp", "directory", &transport).unwrap();

    assert_eq!(owner, "_ldap._tcp.directory.");
    let endpoints: Vec<_> = records
        .iter()
        .map(|record| (record.target.as_str(), record.port))
        .collect();
    assert_eq!(endpoints, [("primary.example.", 636), ("standby.example.", 1636)]);
    assert_eq!(
        calls
            .into_inner()
            .into_iter()
            .map(|(address, name)| (address.to_string(), name))
            .collect::<Vec<_>>(),
        [
            (
                "192.0.2.53:53".to_string(),
                "_ldap._tcp.directory.corp.example.".to_string()
            ),
            (
                "198.51.100.53:53".to_string(),
                "_ldap._tcp.directory.corp.example.".to_string()
            ),
            ("192.0.2.53:53".to_string(), "_ldap._tcp.directory.".to_string()),
        ]
    );
}

#[test]
fn truncated_srv_responses_repeat_the_same_query_over_tcp() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let saved_query = RefCell::new(Vec::new());
    let transport = Script(|protocol, _, _, query: &[u8]| match protocol {
        Protocol::Udp => {
            saved_query.replace(query.to_vec());
            Ok(response(query, 0x02, 0, &[]))
        }
        Protocol::Tcp => {
            assert_eq!(query, &*saved_query.borrow());
            Ok(response(query, 0, 0, &[(0, 389, "directory.example.")]))
        }
    });

    let (owner, records) = lookup_srv_with_transport(&config, "", "", "_ldap._tcp.example.", &transport).unwrap();

    assert_eq!(owner, "_ldap._tcp.example.");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].target, "directory.example.");
    assert_eq!(records[0].port, 389);
}

#[test]
fn final_resolver_failure_includes_the_resolver_and_reason() {
    let config = DnsConf::parse(
        "nameserver 192.0.2.53\nnameserver 198.51.100.53\noptions attempts:1",
        "worker",
    );
    let transport = Script(|protocol, address: SocketAddr, _, query: &[u8]| {
        assert_eq!(protocol, Protocol::Udp);
        if address.ip().to_string() == "192.0.2.53" {
            return Ok(response(query, 0, 2, &[]));
        }
        Err(io::ErrorKind::TimedOut.into())
    });
    let error = lookup_srv_with_transport(&config, "", "", "directory.example.", &transport).unwrap_err();

    assert_eq!(
        error.to_string(),
        "lookup directory.example. on 198.51.100.53:53: i/o timeout"
    );
}

#[test]
fn invalid_srv_targets_report_a_directory_configuration_error() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|_, _, _, query: &[u8]| Ok(response(query, 0, 0, &[(0, 389, "Server Room.example.")])));

    let error = lookup_srv_with_transport(&config, "", "", "directory.example.", &transport).unwrap_err();

    assert_eq!(
        error.to_string(),
        "lookup directory.example.: DNS response contained records which contain invalid names"
    );
}

#[test]
fn malformed_srv_owner_names_are_rejected_even_when_the_endpoint_is_valid() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|_, _, _, query: &[u8]| {
        Ok(response(query, 0, 0, &[(0, 636, "directory.example.")]))
    });

    let error = lookup_srv_with_transport(&config, "", "", "directory floor.example.", &transport).unwrap_err();

    assert_eq!(error.to_string(), "lookup directory floor.example.: SRV header name is invalid");
}

#[test]
fn short_udp_dns_replies_are_reported_without_a_tcp_retry() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|protocol, _, _, _query: &[u8]| {
        assert_eq!(protocol, Protocol::Udp);
        Ok(vec![0, 0])
    });

    let error = lookup_srv_with_transport(&config, "", "", "_ldap._tcp.example.", &transport).unwrap_err();

    assert_eq!(error.to_string(), "lookup _ldap._tcp.example. on 192.0.2.53:53: server misbehaving");
}

#[test]
fn dns_reply_with_a_truncated_question_reports_a_short_read() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|_, _, _, query: &[u8]| Ok(query[..12].to_vec()));

    let error = lookup_srv_with_transport(&config, "ldap", "tcp", "example.", &transport).unwrap_err();

    assert_eq!(error.to_string(), "lookup _ldap._tcp.example. on 192.0.2.53:53: short read");
}

#[test]
fn dns_reply_with_incomplete_srv_endpoint_data_reports_a_short_read() {
    let config = DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    let transport = Script(|_, _, _, query: &[u8]| {
        let mut packet = response(query, 0, 0, &[(0, 636, "directory.example.")]);
        packet.truncate(query.len() + 14);
        Ok(packet)
    });

    let error = lookup_srv_with_transport(&config, "ldap", "tcp", "example.", &transport).unwrap_err();

    assert_eq!(error.to_string(), "lookup _ldap._tcp.example. on 192.0.2.53:53: short read");
}
