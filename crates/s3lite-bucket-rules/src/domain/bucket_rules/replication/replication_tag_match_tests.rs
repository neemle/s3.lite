use crate::domain::bucket_rules::replication::{OBJECT_REPLICATION_TYPE, ObjectOpts, parse_config};

#[test]
fn replication_and_filters_require_every_tag() {
    let document = br#"<ReplicationConfiguration><Rule><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Destination><Bucket>arn:s3lite:replication::archive</Bucket></Destination><Filter><And><Prefix>reports/</Prefix><Tag><Key>team</Key><Value>finance</Value></Tag><Tag><Key>visibility</Key><Value>public</Value></Tag></And></Filter></Rule></ReplicationConfiguration>"#;
    let config = parse_config(&mut document.as_slice()).unwrap();
    config.ensure_valid("source", false).unwrap();
    let mut object = ObjectOpts {
        name: "reports/quarterly.csv".into(),
        op_type: OBJECT_REPLICATION_TYPE,
        ..Default::default()
    };
    object.user_tags = "team=finance&visibility=public&quarter=4".into();
    assert!(config.replicate(&object));
    object.user_tags = "team=finance".into();
    assert!(!config.replicate(&object));
    object.user_tags = "team=finance&visibility=private".into();
    assert!(!config.replicate(&object));
}
