use crate::common::*;
use s3lite_bucket_rules::internal::bucket::lifecycle::*;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_time::Timestamp;
use std::collections::HashMap;

pub(super) const EXPIRE: &str = "<Expiration><Days>5</Days></Expiration>";

pub(super) const ALL_ELEMENTS_DOCUMENT: &str = "<Rule><ID>a</ID><Filter><And><Prefix>p/</Prefix><ObjectSizeGreaterThan>100</ObjectSizeGreaterThan>\
     <ObjectSizeLessThan>1000</ObjectSizeLessThan></And></Filter><Status>Enabled</Status>\
     <Expiration><Days>5</Days></Expiration><Transition><Days>3</Days><StorageClass>COLD</StorageClass></Transition>\
     <NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays><NewerNoncurrentVersions>4</NewerNoncurrentVersions>\
     </NoncurrentVersionExpiration><NoncurrentVersionTransition><NoncurrentDays>7</NoncurrentDays>\
     <StorageClass>ARCH</StorageClass></NoncurrentVersionTransition></Rule>\
     <Rule><ID>b</ID><Filter><Tag><Key>k</Key><Value>v</Value></Tag></Filter><Status>Enabled</Status>\
     <Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>\
     <Transition><Date>2030-01-01T00:00:00Z</Date><StorageClass>COLD</StorageClass></Transition></Rule>\
     <Rule><ID>c</ID><Filter><ObjectSizeLessThan>500</ObjectSizeLessThan></Filter><Status>Enabled</Status>\
     <Expiration><Date>2030-06-01T00:00:00Z</Date></Expiration></Rule>\
     <Rule><ID>d</ID><Prefix>old/</Prefix><Status>Enabled</Status><DelMarkerExpiration><Days>9</Days></DelMarkerExpiration></Rule>\
     <Rule><Status>Enabled</Status><Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule>\
     <ExpiryUpdatedAt>2024-03-05T10:00:00Z</ExpiryUpdatedAt>";

pub(super) const MARSHALLED_PARTS: [&str; 12] = [
    "<And><ObjectSizeGreaterThan>100</ObjectSizeGreaterThan><ObjectSizeLessThan>1000</ObjectSizeLessThan><Prefix>p/</Prefix></And>",
    "<Tag><Key>k</Key><Value>v</Value></Tag>",
    "<NoncurrentDays>2</NoncurrentDays><NewerNoncurrentVersions>4</NewerNoncurrentVersions>",
    "<NoncurrentVersionTransition><NoncurrentDays>7</NoncurrentDays><StorageClass>ARCH</StorageClass>",
    "<ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker>",
    "<Transition><Date>2030-01-01T00:00:00Z</Date><StorageClass>COLD</StorageClass></Transition>",
    "<Filter><ObjectSizeLessThan>500</ObjectSizeLessThan></Filter>",
    "<Date>2030-06-01T00:00:00Z</Date>",
    "<DelMarkerExpiration><Days>9</Days></DelMarkerExpiration>",
    "<Prefix>old/</Prefix>",
    "<ExpiredObjectAllVersions>true</ExpiredObjectAllVersions>",
    "<ExpiryUpdatedAt>2024-03-05T10:00:00Z</ExpiryUpdatedAt>",
];

pub(super) const EXPIRATION_REFUSALS: [(&str, &str); 15] = [
    ("<Expiration><Days>1</Days><Date>2030-01-01T00:00:00Z</Date></Expiration>", "Exactly one of Days"),
    ("<Expiration><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>", "ExpiredObjectAllVersions"),
    ("<Expiration><Days>1</Days><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>", "Delete marker"),
    (
        "<Expiration><Date>2030-01-01T00:00:00Z</Date><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>",
        "Delete marker",
    ),
    ("<Expiration></Expiration>", "not well-formed"),
    ("<Expiration><Date>junk</Date></Expiration>", "ISO 8601"),
    ("<Expiration><Date>2030-01-01T01:00:00Z</Date></Expiration>", "midnight"),
    ("<Expiration><Date>2030-01-01T00:30:00Z</Date></Expiration>", "midnight"),
    ("<Expiration><Date>2030-01-01T00:00:30Z</Date></Expiration>", "midnight"),
    ("<Expiration><Date>2030-01-01T00:00:00.5Z</Date></Expiration>", "midnight"),
    ("<Expiration><Date>2030-01-01T00:00:00+00:00</Date></Expiration>", "midnight"),
    ("<Expiration><Days>x</Days></Expiration>", "invalid digit"),
    ("<Expiration><Days>-3</Days></Expiration>", "Days must be positive integer"),
    ("<Expiration><Days></Days></Expiration>", "Days must be positive integer"),
    ("<Expiration><ExpiredObjectDeleteMarker>maybe</ExpiredObjectDeleteMarker></Expiration>", "strconv.ParseBool"),
];

pub(super) const EXPIRATIONS_ALLOWED: [&str; 4] = [
    "<Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>",
    "<Expiration><Date>2030-01-01T00:00:00z</Date></Expiration>",
    "<Expiration><Date>2030-01-01T00:00:00Z</Date></Expiration>",
    "<Expiration><Days>7</Days><ExpiredObjectAllVersions>1</ExpiredObjectAllVersions></Expiration>",
];
