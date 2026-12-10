use crate::cmd::get_resource_of;

#[test]
fn the_reserved_host_is_the_one_of_the_volume_that_is_open() {
    let domains = ["files.example.net".to_owned()];
    // on the native volume `s3lite` is the server and `minio` a bucket; on the volume of the other server it is the other way round
    assert_eq!(get_resource_of("/health/live", "s3lite.files.example.net", &domains, Some("s3lite")).unwrap(), "/health/live");
    assert_eq!(get_resource_of("/key", "minio.files.example.net", &domains, Some("s3lite")).unwrap(), "/minio/key");
    assert_eq!(get_resource_of("/key", "s3lite.files.example.net", &domains, Some("minio")).unwrap(), "/s3lite/key");
    assert_eq!(get_resource_of("/health/live", "minio.files.example.net:9000", &domains, Some("minio")).unwrap(), "/health/live");
    // a volume that reserves no name sends every bucket host to its bucket
    assert_eq!(get_resource_of("/key", "s3lite.files.example.net", &domains, None).unwrap(), "/s3lite/key");
}
