use super::URL;
use crate::domain::kernel::net::parse_httpurl;

#[test]
fn ipv6_http_authorities_stay_bracketed_and_round_trip_with_their_zone_and_port() {
    for (input, canonical, port) in [
        ("http://[2001:db8::42]:80/object", "http://[2001:db8::42]/object", ""),
        ("https://[2001:db8::42]:443/object", "https://[2001:db8::42]/object", ""),
        ("https://[2001:db8::42]:9443/object", "https://[2001:db8::42]:9443/object", "9443"),
        ("http://[fe80::1%25eth0]:80/", "http://[fe80::1%25eth0]/", ""),
    ] {
        let parsed = parse_httpurl(input).unwrap();
        assert_eq!(parsed.string(), canonical, "{input}");
        let encoded = serde_json::to_string(&parsed).unwrap();
        let decoded: URL = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.hostname(), parsed.hostname());
        assert_eq!(decoded.port(), port);
        assert_eq!(decoded.string(), canonical);
    }
}
