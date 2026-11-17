//! PORT OF go-src/cmd/api-resources.go (153 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use base64::Engine as _;

// url.Values == map[string][]string
type UrlValues = HashMap<String, Vec<String>>;

fn valuesGet(values: &UrlValues, key: &str) -> String {
    match values.get(key) {
        Some(v) if !v.is_empty() => v[0].clone(),
        _ => String::new(),
    }
}

// Parse bucket url queries for ?uploads
pub fn getBucketMultipartResources(values: &UrlValues) -> (String, String, String, String, i64, String, APIErrorCode) {
    let mut prefix = String::new();
    let mut keyMarker = String::new();
    let mut uploadIDMarker = String::new();
    let mut delimiter = String::new();
    let mut maxUploads: i64 = 0;
    let mut encodingType = String::new();
    let mut errCode = ErrNone;

    if valuesGet(values, "max-uploads") != "" {
        match valuesGet(values, "max-uploads").parse::<i64>() {
            Ok(v) => maxUploads = v,
            Err(_) => {
                errCode = ErrInvalidMaxUploads;
                return (prefix, keyMarker, uploadIDMarker, delimiter, maxUploads, encodingType, errCode);
            }
        }
    } else {
        maxUploads = maxUploadsList as i64;
    }

    prefix = valuesGet(values, "prefix");
    keyMarker = valuesGet(values, "key-marker");
    uploadIDMarker = valuesGet(values, "upload-id-marker");
    delimiter = valuesGet(values, "delimiter");
    encodingType = valuesGet(values, "encoding-type");
    (prefix, keyMarker, uploadIDMarker, delimiter, maxUploads, encodingType, errCode)
}

// Parse object url queries
pub fn getObjectResources(values: &UrlValues) -> (String, i64, i64, String, APIErrorCode) {
    let mut uploadID = String::new();
    let mut partNumberMarker: i64 = 0;
    let mut maxParts: i64 = 0;
    let mut encodingType = String::new();
    let mut errCode = ErrNone;

    if valuesGet(values, "max-parts") != "" {
        match valuesGet(values, "max-parts").parse::<i64>() {
            Ok(v) => maxParts = v,
            Err(_) => {
                errCode = ErrInvalidMaxParts;
                return (uploadID, partNumberMarker, maxParts, encodingType, errCode);
            }
        }
    } else {
        maxParts = maxPartsList as i64;
    }

    if valuesGet(values, "part-number-marker") != "" {
        match valuesGet(values, "part-number-marker").parse::<i64>() {
            Ok(v) => partNumberMarker = v,
            Err(_) => {
                errCode = ErrInvalidPartNumberMarker;
                return (uploadID, partNumberMarker, maxParts, encodingType, errCode);
            }
        }
    }

    uploadID = valuesGet(values, "uploadId");
    encodingType = valuesGet(values, "encoding-type");
    (uploadID, partNumberMarker, maxParts, encodingType, errCode)
}
