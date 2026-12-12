use super::*;

fn bucket_of(domains: &Domains, host: &str) -> Option<String> {
    domains.parse_host_header(host).unwrap().bucket().map(str::to_string)
}

#[test]
fn a_host_under_a_domain_names_the_bucket() {
    let domains = Domains::of(&["s3.example.com".to_string()]).unwrap();
    assert_eq!(bucket_of(&domains, "photos.s3.example.com"), Some("photos".to_string()));
    assert_eq!(bucket_of(&domains, "photos.s3.example.com:9000"), Some("photos".to_string()));
    assert_eq!(bucket_of(&domains, "s3.example.com"), None);
}

#[test]
fn any_other_host_is_a_path_style_host() {
    let domains = Domains::of(&["s3.example.com".to_string()]).unwrap();
    assert_eq!(bucket_of(&domains, "localhost:9000"), None);
    assert_eq!(bucket_of(&domains, "mybucket"), None, "no CNAME-style buckets");
    assert_eq!(bucket_of(&domains, "10.0.0.7:9000"), None);
}

#[test]
fn the_reserved_name_of_the_server_is_path_style() {
    let domains = Domains::of(&["s3.example.com".to_string()]).unwrap();
    assert_eq!(bucket_of(&domains, &format!("{SYS_RESERVED_BUCKET}.s3.example.com")), None);
}

#[test]
fn no_domain_no_virtual_host_parser() {
    assert!(Domains::of(&[]).is_none());
}

#[test]
fn bucket_names_follow_the_strict_rules() {
    assert!(StrictNames.validate_bucket_name("my-bucket.1"));
    assert!(!StrictNames.validate_bucket_name("My_Bucket"));
    assert!(!StrictNames.validate_bucket_name("ab"));
}

#[test]
fn the_service_takes_signature_v2_and_five_tib_objects() {
    let snapshot = config().snapshot();
    assert!(snapshot.enable_sig_v2);
    assert_eq!(snapshot.put_object_max_size, Some(5 << 40));
    assert!(snapshot.expected_region.is_none());
}

#[test]
fn on_the_volume_of_another_server_the_native_name_is_a_bucket_host() {
    let list = ["s3.example.com".to_string()];
    let other = Domains::for_volume(&list, Some("acme")).unwrap();
    assert_eq!(bucket_of(&other, "s3lite.s3.example.com"), Some("s3lite".to_string()), "a bucket like any other on that volume");
    assert_eq!(bucket_of(&other, "acme.s3.example.com"), None, "the name that volume reserves is the server");
    let none = Domains::for_volume(&list, None).unwrap();
    assert_eq!(bucket_of(&none, "s3lite.s3.example.com"), Some("s3lite".to_string()));
}

#[test]
fn an_explicit_port_does_not_change_what_a_host_names_on_that_volume() {
    let list = ["s3.example.com".to_string()];
    let other = Domains::for_volume(&list, Some("acme")).unwrap();
    assert_eq!(bucket_of(&other, "acme.s3.example.com:9000"), None, "an explicit port keeps the server host");
    assert_eq!(bucket_of(&other, "photos.s3.example.com:9000"), Some("photos".to_string()));
}
