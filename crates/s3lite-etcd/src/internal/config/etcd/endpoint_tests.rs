use super::parse_endpoints;

#[test]
fn mixed_endpoint_schemes_fail_configuration_in_either_order() {
    let plain = "http://plain.etcd.example:2379";
    let secure = "https://secure.etcd.example:2379";
    for (first, second) in [(plain, secure), (secure, plain)] {
        let error = parse_endpoints(&format!("{first},{second}")).unwrap_err();
        assert!(error.to_string().contains(&format!("all endpoints should be https or http: {second}")));
    }
}
