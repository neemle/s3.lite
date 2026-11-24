use super::AsStdUrl;
use crate::s3_client as s3c;

#[test]
fn every_url_type_of_the_port_reads_as_the_std_url() {
    let std_url = ::url::Url::parse("http://node1:9000/path").unwrap();
    assert_eq!(std_url.as_std_url(), std_url);
    let client = s3c::URL { scheme: "https".to_string(), host: "node2:9000".to_string(), path: "/p".to_string(), raw_query: String::new() };
    assert_eq!(client.as_std_url().host_str(), Some("node2"));
    let kit = s3lite_urlkit::parse_text("http://node3:9000/x").unwrap();
    assert_eq!(kit.as_std_url().host_str(), Some("node3"));
    // a text that is no URL becomes a URL that no target has
    assert_eq!(s3lite_urlkit::URL::default().as_std_url().host_str(), Some("invalid.invalid"));
}
