use super::{AMQPArgs, amqp_dial_uri};

#[test]
fn a_configured_amqp_ipv6_address_reaches_the_dialer() {
    let args = AMQPArgs {
        enable: true,
        url: "amqps://[2001:db8::9]:5673/events".into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();

    let address = amqp_dial_uri(&args.url);

    assert_eq!(address.authority.host, "2001:db8::9");
    assert_eq!(address.authority.port, 5673);
    assert_eq!(address.vhost, "events");
}
