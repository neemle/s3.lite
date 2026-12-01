use super::*;
use std::collections::HashMap;

#[test]
fn network_membership_masks_host_bits_and_respects_address_families() {
    let office = parse_cidr("192.0.2.67/26").unwrap();
    assert_eq!(office.string(), "192.0.2.64/26");
    assert!(office.includes(&[192, 0, 2, 64]));
    assert!(office.includes(&parse_ip("192.0.2.127").unwrap()));
    assert!(!office.includes(&parse_ip("192.0.2.128").unwrap()));
    assert!(!office.includes(&parse_ip("2001:db8::1").unwrap()));
    assert!(!office.includes(&[192, 0, 2]));
    assert!(parse_ip("192.0.2.66:443").is_none());

    let subnet = parse_cidr("2001:db8:25::ab/64").unwrap();
    assert_eq!(subnet.string(), "2001:db8:25::/64");
    assert!(subnet.includes(&parse_ip("2001:db8:25::ffff").unwrap()));
    assert!(!subnet.includes(&parse_ip("2001:db8:24::ffff").unwrap()));
    assert!(!subnet.includes(&parse_ip("192.0.2.65").unwrap()));
    assert!(!subnet.includes(&[192, 0, 2, 65]));

    let mapped = parse_cidr("::ffff:192.0.2.67/122").unwrap();
    assert_eq!(mapped, office);
    assert!(mapped.includes(&parse_ip("::ffff:192.0.2.67").unwrap()));
    assert!(parse_cidr("0.0.0.0/0").unwrap().includes(&[203, 0, 113, 1]));
    assert!(parse_cidr("::/0").unwrap().includes(&parse_ip("2001:db8::1").unwrap()));
}

#[test]
fn cidr_syntax_errors_keep_the_address_that_could_not_be_parsed() {
    for input in [
        "192.0.2.9",
        "office/24",
        "192.0.2.9/",
        "192.0.2.9/+24",
        "192.0.2.9/24bits",
        "192.0.2.9/33",
        "2001:db8::1/129",
        "192.0.2.9/9999999999",
    ] {
        assert_eq!(parse_cidr(input).unwrap_err(), format!("invalid CIDR address: {input}"));
    }
}

#[test]
fn source_ip_conditions_match_and_invert_network_membership() {
    let key = AWS_SOURCE_IP.to_key();
    let networks = new_value_set([new_string_value("192.0.2.67"), new_string_value("2001:db8:25::/64")]);
    let allowed = parse_ip_address_func(key.clone(), &networks, "").unwrap();
    let outside = parse_not_ip_address_func(key.clone(), &networks, "").unwrap();
    for (address, expected) in [
        ("192.0.2.67", true),
        ("192.0.2.68", false),
        ("2001:db8:25::3", true),
        ("203.0.113.6", false),
        ("not an address", false),
    ] {
        let values = HashMap::from([(key.name(), vec![address.to_owned()])]);
        assert_eq!(allowed.evaluate(&values), expected);
        assert_eq!(outside.evaluate(&values), !expected);
    }
    assert!(!allowed.evaluate(&HashMap::new()));
    assert!(outside.evaluate(&HashMap::new()));
    assert_eq!(allowed.name().to_string(), "IpAddress");
    assert_eq!(allowed.key(), key);
    assert_eq!(
        allowed.to_string(),
        "IpAddress:aws:SourceIp:[192.0.2.67/32 2001:db8:25::/64]"
    );
    assert_eq!(
        allowed.to_map()[&key],
        new_value_set([new_string_value("192.0.2.67/32"), new_string_value("2001:db8:25::/64")])
    );

    assert!(
        parse_ip_address_func(AWS_USERNAME.to_key(), &networks, "")
            .unwrap_err()
            .contains("only aws:SourceIp key")
    );
    let invalid = new_value_set([new_string_value("office-laptop")]);
    assert!(
        parse_not_ip_address_func(key.clone(), &invalid, "")
            .unwrap_err()
            .contains("must be CIDR string")
    );
    let invalid = new_value_set([Value::Int(24)]);
    assert!(
        parse_ip_address_func(key, &invalid, "")
            .unwrap_err()
            .contains("must be string representation of CIDR")
    );
}
