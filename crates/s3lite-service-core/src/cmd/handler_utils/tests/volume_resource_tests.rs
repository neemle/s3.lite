use crate::cmd::get_resource_of;

#[test]
fn the_reserved_host_is_the_one_of_the_volume_that_is_open() {
    let domains = ["files.example.net".to_owned()];
    // on the native volume `s3lite` is the server and `acme` a bucket; on the volume of the other server it is the other way round
    assert_eq!(get_resource_of("/health/live", "s3lite.files.example.net", &domains, Some("s3lite")).unwrap(), "/health/live");
    assert_eq!(get_resource_of("/key", "acme.files.example.net", &domains, Some("s3lite")).unwrap(), "/acme/key");
    assert_eq!(get_resource_of("/key", "s3lite.files.example.net", &domains, Some("acme")).unwrap(), "/s3lite/key");
    assert_eq!(get_resource_of("/health/live", "acme.files.example.net:9000", &domains, Some("acme")).unwrap(), "/health/live");
    // a volume that reserves no name sends every bucket host to its bucket
    assert_eq!(get_resource_of("/key", "s3lite.files.example.net", &domains, None).unwrap(), "/s3lite/key");
}

#[test]
fn the_reserved_host_comparison_is_on_the_name_of_the_host() {
    assert!(crate::cmd::is_reserved_host("acme.files.example.net", "files.example.net", Some("acme")));
    assert!(!crate::cmd::is_reserved_host("s3lite.files.example.net", "files.example.net", Some("acme")));
    assert!(!crate::cmd::is_reserved_host("acme.files.example.net", "files.example.net", None));
}
