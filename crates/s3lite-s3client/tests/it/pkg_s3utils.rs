//! `pkg::s3utils`: endpoint classification, bucket and object name validation, path/query encoding.
use s3lite_s3client::s3utils::*;
use std::collections::HashMap;

#[test]
fn region_is_derived_from_amazon_hosts() {
    assert_eq!(get_region_from_url("s3.amazonaws.com"), "us-east-1");
    assert_eq!(get_region_from_url("s3-external-1.amazonaws.com"), "us-east-1");
    assert_eq!(get_region_from_url("s3.eu-west-2.amazonaws.com"), "eu-west-2");
    assert_eq!(get_region_from_url("s3-eu-west-2.amazonaws.com:443"), "eu-west-2");
    assert_eq!(get_region_from_url("s3.dualstack.us-west-1.amazonaws.com"), "us-west-1");
    assert_eq!(get_region_from_url("s3.cn-north-1.amazonaws.com.cn"), "cn-north-1");
    assert_eq!(get_region_from_url("my-lb.elb.us-east-1.amazonaws.com"), "");
    assert_eq!(get_region_from_url("my-lb.elb.cn-north-1.amazonaws.com.cn"), "");
    assert_eq!(get_region_from_url("play.example.com"), "");
    assert_eq!(get_region_from_url(""), "");
}

#[test]
fn endpoint_classifiers() {
    assert!(is_amazon_endpoint("s3.amazonaws.com"));
    assert!(is_amazon_endpoint("s3-external-1.amazonaws.com:443"));
    assert!(is_amazon_endpoint("s3.cn-north-1.amazonaws.com.cn"));
    assert!(is_amazon_endpoint("s3.us-west-2.amazonaws.com"));
    assert!(!is_amazon_endpoint("example.com"));
    assert!(is_amazon_fips_gov_cloud_endpoint("s3-fips-us-gov-west-1.amazonaws.com"));
    assert!(is_amazon_fips_gov_cloud_endpoint("s3-fips.us-gov-west-1.amazonaws.com"));
    assert!(is_amazon_fips_gov_cloud_endpoint("s3-fips.us-gov-east-1.amazonaws.com:443"));
    assert!(!is_amazon_fips_gov_cloud_endpoint("s3.amazonaws.com"));
    assert!(is_google_endpoint("storage.googleapis.com"));
    assert!(is_google_endpoint("storage.googleapis.com:443"));
    assert!(!is_google_endpoint("example.com"));
    assert!(is_aliyun_oss_endpoint("oss-cn-hangzhou.aliyuncs.com"));
    assert!(!is_aliyun_oss_endpoint("example.com"));
}

#[test]
fn virtual_host_style_support() {
    assert!(is_virtual_host_supported(true, "s3.amazonaws.com", "bucket"));
    assert!(is_virtual_host_supported(false, "storage.googleapis.com", "my.bucket"));
    assert!(!is_virtual_host_supported(true, "s3.amazonaws.com", "my.bucket"), "dots break the https certificate");
    assert!(!is_virtual_host_supported(false, "127.0.0.1:9000", "bucket"));
}

#[test]
fn path_encoding() {
    assert_eq!(encode_path("dir/file-1_2.3~x"), "dir/file-1_2.3~x");
    assert_eq!(encode_path("a b"), "a%20b");
    assert_eq!(encode_path("a+b&c=d"), "a%2Bb%26c%3Dd");
    assert_eq!(encode_path("\u{00e9}"), "%C3%A9");
    assert_eq!(encode_path("\u{1F600}"), "%F0%9F%98%80");
    assert_eq!(query_escape("a/b c"), "a%2Fb%20c");
    assert_eq!(query_encode(&HashMap::new()), "");
    let mut v = HashMap::new();
    v.insert("b".to_string(), vec!["2".to_string(), "x y".to_string()]);
    v.insert("a".to_string(), vec!["1/2".to_string()]);
    assert_eq!(query_encode(&v), "a=1%2F2&b=2&b=x%20y");
}

#[test]
fn bucket_name_rules() {
    for ok in ["abc", "my-bucket", "my.bucket", "A1b", &"a".repeat(63)] {
        assert!(is_valid_bucket_name(ok), "{}", ok);
        assert!(check_valid_bucket_name(ok).is_ok());
    }
    let cases: [(&str, &str); 7] = [
        ("", "Bucket name cannot be empty"),
        ("  ", "Bucket name cannot be empty"),
        ("ab", "Bucket name cannot be shorter than 3 characters"),
        ("1.2.3.4", "Bucket name cannot be an ip address"),
        ("a..b", "Bucket name contains invalid characters"),
        ("a.-b", "Bucket name contains invalid characters"),
        ("a-.b", "Bucket name contains invalid characters"),
    ];
    for (name, message) in cases {
        assert_eq!(check_valid_bucket_name(name).unwrap_err().to_string(), message, "{name:?}");
        assert!(!is_valid_bucket_name(name));
    }
    assert_eq!(check_valid_bucket_name(&"a".repeat(64)).unwrap_err().to_string(), "Bucket name cannot be longer than 63 characters");
    assert!(check_valid_bucket_name("bad$name").is_err());
    assert!(check_valid_bucket_name("-abc").is_err());
    // lenient mode accepts upper case and underscores, strict does not
    assert!(is_valid_bucket_name("My_Bucket"));
    assert!(!is_valid_bucket_name_strict("My_Bucket"));
    assert!(check_valid_bucket_name_strict("My_Bucket").is_err());
    assert!(is_valid_bucket_name_strict("my-bucket.1"));
    assert!(check_valid_bucket_name_strict("a..b").is_err());
}

#[test]
fn object_name_rules() {
    assert!(is_valid_object_name("dir/file.txt"));
    assert!(is_valid_object_name(&"k".repeat(1024)));
    assert_eq!(check_valid_object_name("").unwrap_err().to_string(), "Object name cannot be empty");
    assert!(check_valid_object_name("   ").is_err());
    assert_eq!(check_valid_object_name(&"k".repeat(1025)).unwrap_err().to_string(), "Object name cannot be longer than 1024 characters");
    assert!(!is_valid_object_name(&"k".repeat(1025)));
    assert!(is_valid_object_prefix(""));
    assert!(is_valid_object_prefix("dir/"));
    assert!(!is_valid_object_prefix(&"k".repeat(1025)));
    assert!(check_valid_object_name_prefix(&"k".repeat(1025)).is_err());
}

#[test]
fn digests() {
    assert_eq!(sum_md5_base64(b""), "1B2M2Y8AsgTpgAmY7PhCfg==");
    assert_eq!(sum_md5_base64(b"hello"), "XUFAKrxLKna5cZ2REBfFkg==");
    assert_eq!(sum_sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(sum_sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}
