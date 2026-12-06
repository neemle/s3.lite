use crate::domain::bucket_rules::replication::parse_config;

#[test]
fn replication_rejects_delete_markers_for_tags_inside_and_filters() {
    let document = br#"<ReplicationConfiguration><Rule><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Destination><Bucket>arn:s3lite:replication::archive</Bucket></Destination><Filter><And><Prefix>reports/</Prefix><Tag><Key>team</Key><Value>finance</Value></Tag></And></Filter></Rule></ReplicationConfiguration>"#;
    let mut config = parse_config(&mut document.as_slice()).unwrap();
    let error = config.ensure_valid("source", false).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Delete marker replication is not supported if any Tag filter is specified")
    );
    config.rules[0].filter.and.tags.clear();
    assert!(config.ensure_valid("source", false).is_ok());
}
