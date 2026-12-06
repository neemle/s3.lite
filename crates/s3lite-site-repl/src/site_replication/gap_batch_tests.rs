//! More arms of the pure parts: the tally of a bucket whose configurations are all valid, the documents of an XML reader that
//! cannot be read, and the replicated documents that are applied (the arms of a function that a test of its failures leaves out).
use super::*;
use super::bucket_config_tally::BucketConfigTally;
use super::err_sr::{apply_config_updates, xml_unmarshal};
use crate::admin_types;
use crate::internal::bucket::replication as sreplication;
use crate::{BUCKET_TAGGING_CONFIG, BucketMetadata};
use base64::Engine;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text)
}

const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";
const REPLICATION: &str = "<ReplicationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Rule><ID>site-repl-a</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:s3lite:replication::6b9f2c1e-7a53-4f0e-9a41-0d2c3b4a5f60:photos</Bucket></Destination></Rule></ReplicationConfiguration>";

#[test]
fn the_configurations_of_a_site_that_all_parse_are_kept_in_the_tally() {
    let mut valid = SrBucketMetaInfo { deployment_id: "a".to_string(), ..Default::default() };
    valid.sr_bucket_info.policy = POLICY.as_bytes().to_vec();
    valid.sr_bucket_info.replication_config = Some(b64(REPLICATION));
    valid.sr_bucket_info.cors_config = Some(b64(CORS));
    valid.sr_bucket_info.cors_config_updated_at = Timestamp::from_secs_nanos(5, 0);
    let mut deleted = SrBucketMetaInfo { deployment_id: "b".to_string(), ..Default::default() };
    deleted.sr_bucket_info.cors_config_updated_at = Timestamp::from_secs_nanos(9, 0);
    let tally = BucketConfigTally::collect("photos", &[valid, deleted]);
    assert!(tally.policies.has(0) && tally.replication.has(0) && tally.cors.has(0));
    assert!(!tally.cors.has(1), "a removed CORS configuration is not a configuration");
}

#[test]
fn an_xml_document_is_read_or_refused_for_its_bytes_and_for_its_text() {
    let read: anyhow::Result<sreplication::Config> = xml_unmarshal(REPLICATION.as_bytes());
    assert_eq!(read.unwrap().rules.len(), 1);
    let not_utf8: anyhow::Result<sreplication::Config> = xml_unmarshal(&[0xff, 0xfe, 0xfd]);
    assert!(not_utf8.is_err());
    let not_xml: anyhow::Result<sreplication::Config> = xml_unmarshal(b"<ReplicationConfiguration><Rule>");
    assert!(not_xml.is_err());
}

#[test]
fn a_replicated_document_that_is_newer_than_the_bucket_is_applied() {
    let item = admin_types::SRBucketMeta { bucket: "photos".into(), updated_at: Timestamp::from_secs_nanos(20, 0), ..Default::default() };
    let mut metadata = BucketMetadata { created: Timestamp::from_secs_nanos(10, 0), name: "photos".into(), ..Default::default() };
    let updates = HashMap::from([(BUCKET_TAGGING_CONFIG.to_string(), b"<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>".to_vec())]);
    assert!(apply_config_updates(&item, &mut metadata, &updates).unwrap());
    assert!(!metadata.tagging_config_xml.is_empty());
}
