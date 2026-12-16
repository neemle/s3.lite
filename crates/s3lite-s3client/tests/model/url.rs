//! The parts of an endpoint URL.
use s3lite_s3client::URL;

fn with_host(host: &str) -> URL {
    URL {
        host: host.into(),
        ..Default::default()
    }
}

#[test]
fn the_host_and_the_port_are_told_apart() {
    for (host, name, port) in [
        ("server:9000", "server", "9000"),
        ("server", "server", ""),
        ("server:", "server:", ""),
        ("[::1]:9000", "::1", "9000"),
        ("[::1", "[::1", ""),
    ] {
        let url = with_host(host);
        assert_eq!(
            (url.hostname(), url.port()),
            (name.to_string(), port.to_string()),
            "{host}"
        );
    }
}

#[test]
fn the_text_of_a_url_holds_every_part() {
    let url = URL {
        scheme: "https".into(),
        host: "server:9000".into(),
        path: "/bucket".into(),
        raw_query: "list-type=2".into(),
    };
    assert_eq!(url.to_string(), "https://server:9000/bucket?list-type=2");
    assert_eq!(with_host("server").string(), "server");
    let converted = url.to_net_url();
    assert_eq!(
        (converted.host.as_str(), converted.path.as_str()),
        ("server:9000", "/bucket")
    );
}
