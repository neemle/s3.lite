//! `pkg::s3utils`: endpoint classification, bucket and object name validation, path/query encoding.
use s3lite_s3client::s3utils::*;
use std::collections::HashMap;

#[test]
fn region_is_derived_from_amazon_hosts() {
    assert_eq!(GetRegionFromURL("s3.amazonaws.com"), "us-east-1");
    assert_eq!(GetRegionFromURL("s3-external-1.amazonaws.com"), "us-east-1");
    assert_eq!(GetRegionFromURL("s3.eu-west-2.amazonaws.com"), "eu-west-2");
    assert_eq!(GetRegionFromURL("s3-eu-west-2.amazonaws.com:443"), "eu-west-2");
    assert_eq!(GetRegionFromURL("s3.dualstack.us-west-1.amazonaws.com"), "us-west-1");
    assert_eq!(GetRegionFromURL("s3.cn-north-1.amazonaws.com.cn"), "cn-north-1");
    assert_eq!(GetRegionFromURL("my-lb.elb.us-east-1.amazonaws.com"), "");
    assert_eq!(GetRegionFromURL("my-lb.elb.cn-north-1.amazonaws.com.cn"), "");
    assert_eq!(GetRegionFromURL("play.example.com"), "");
    assert_eq!(GetRegionFromURL(""), "");
}

#[test]
fn endpoint_classifiers() {
    assert!(IsAmazonEndpoint("s3.amazonaws.com"));
    assert!(IsAmazonEndpoint("s3-external-1.amazonaws.com:443"));
    assert!(IsAmazonEndpoint("s3.cn-north-1.amazonaws.com.cn"));
    assert!(IsAmazonEndpoint("s3.us-west-2.amazonaws.com"));
    assert!(!IsAmazonEndpoint("example.com"));
    assert!(IsAmazonFIPSGovCloudEndpoint("s3-fips-us-gov-west-1.amazonaws.com"));
    assert!(IsAmazonFIPSGovCloudEndpoint("s3-fips.us-gov-west-1.amazonaws.com"));
    assert!(IsAmazonFIPSGovCloudEndpoint("s3-fips.us-gov-east-1.amazonaws.com:443"));
    assert!(!IsAmazonFIPSGovCloudEndpoint("s3.amazonaws.com"));
    assert!(IsGoogleEndpoint("storage.googleapis.com"));
    assert!(IsGoogleEndpoint("storage.googleapis.com:443"));
    assert!(!IsGoogleEndpoint("example.com"));
    assert!(IsAliyunOSSEndpoint("oss-cn-hangzhou.aliyuncs.com"));
    assert!(!IsAliyunOSSEndpoint("example.com"));
}

#[test]
fn virtual_host_style_support() {
    assert!(IsVirtualHostSupported(true, "s3.amazonaws.com", "bucket"));
    assert!(IsVirtualHostSupported(false, "storage.googleapis.com", "my.bucket"));
    assert!(!IsVirtualHostSupported(true, "s3.amazonaws.com", "my.bucket"), "dots break the https certificate");
    assert!(!IsVirtualHostSupported(false, "127.0.0.1:9000", "bucket"));
}

#[test]
fn path_encoding() {
    assert_eq!(EncodePath("dir/file-1_2.3~x"), "dir/file-1_2.3~x");
    assert_eq!(EncodePath("a b"), "a%20b");
    assert_eq!(EncodePath("a+b&c=d"), "a%2Bb%26c%3Dd");
    assert_eq!(EncodePath("\u{00e9}"), "%C3%A9");
    assert_eq!(EncodePath("\u{1F600}"), "%F0%9F%98%80");
    assert_eq!(QueryEscape("a/b c"), "a%2Fb%20c");
    assert_eq!(QueryEncode(&HashMap::new()), "");
    let mut v = HashMap::new();
    v.insert("b".to_string(), vec!["2".to_string(), "x y".to_string()]);
    v.insert("a".to_string(), vec!["1/2".to_string()]);
    assert_eq!(QueryEncode(&v), "a=1%2F2&b=2&b=x%20y");
}

#[test]
fn bucket_name_rules() {
    for ok in ["abc", "my-bucket", "my.bucket", "A1b", &"a".repeat(63)] {
        assert!(IsValidBucketName(ok), "{}", ok);
        assert!(CheckValidBucketName(ok).is_ok());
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
    for (name, msg) in cases {
        assert_eq!(CheckValidBucketName(name).unwrap_err().to_string(), msg, "{:?}", name);
        assert!(!IsValidBucketName(name));
    }
    assert_eq!(CheckValidBucketName(&"a".repeat(64)).unwrap_err().to_string(), "Bucket name cannot be longer than 63 characters");
    assert!(CheckValidBucketName("bad$name").is_err());
    assert!(CheckValidBucketName("-abc").is_err());
    // lenient mode accepts upper case and underscores, strict does not
    assert!(IsValidBucketName("My_Bucket"));
    assert!(!IsValidBucketNameStrict("My_Bucket"));
    assert!(CheckValidBucketNameStrict("My_Bucket").is_err());
    assert!(IsValidBucketNameStrict("my-bucket.1"));
    assert!(CheckValidBucketNameStrict("a..b").is_err());
}

#[test]
fn object_name_rules() {
    assert!(IsValidObjectName("dir/file.txt"));
    assert!(IsValidObjectName(&"k".repeat(1024)));
    assert_eq!(CheckValidObjectName("").unwrap_err().to_string(), "Object name cannot be empty");
    assert!(CheckValidObjectName("   ").is_err());
    assert_eq!(CheckValidObjectName(&"k".repeat(1025)).unwrap_err().to_string(), "Object name cannot be longer than 1024 characters");
    assert!(!IsValidObjectName(&"k".repeat(1025)));
    assert!(IsValidObjectPrefix(""));
    assert!(IsValidObjectPrefix("dir/"));
    assert!(!IsValidObjectPrefix(&"k".repeat(1025)));
    assert!(CheckValidObjectNamePrefix(&"k".repeat(1025)).is_err());
}

#[test]
fn digests() {
    assert_eq!(SumMD5Base64(b""), "1B2M2Y8AsgTpgAmY7PhCfg==");
    assert_eq!(SumMD5Base64(b"hello"), "XUFAKrxLKna5cZ2REBfFkg==");
    assert_eq!(SumSHA256Hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(SumSHA256Hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}
