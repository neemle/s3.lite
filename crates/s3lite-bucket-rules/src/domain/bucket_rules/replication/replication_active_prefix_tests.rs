use super::parse_config;

#[test]
fn replication_activity_uses_the_prefix_of_an_and_filter() {
    let document = br#"<ReplicationConfiguration><Rule><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Destination><Bucket>arn:s3lite:replication::archive</Bucket></Destination><Filter><And><Prefix>reports/monthly/</Prefix><Tag><Key>team</Key><Value>finance</Value></Tag></And></Filter></Rule></ReplicationConfiguration>"#;
    let config = parse_config(&mut document.as_slice()).unwrap();
    assert!(!config.has_active_rules("photos/", true));
    assert!(!config.has_active_rules("photos/", false));
    assert!(!config.has_active_rules("reports/", false));
    assert!(config.has_active_rules("reports/", true));
    assert!(config.has_active_rules("reports/monthly/2026/", false));
    assert!(config.has_active_rules("reports/monthly/2026/", true));
}
