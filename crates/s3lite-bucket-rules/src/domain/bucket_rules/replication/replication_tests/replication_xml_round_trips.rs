use super::*;

#[test]
fn replication_xml_round_trips_defaults_explicit_statuses_and_storage_classes() {
    let xml = r#"<ReplicationConfiguration><Role>backup-role</Role>
        <Rule><ID>legacy-target</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Destination><Bucket>arn:aws:s3:::archive</Bucket><StorageClass>STANDARD</StorageClass></Destination><Filter><Prefix>reports/</Prefix></Filter></Rule>
        <Rule><Status>Disabled</Status><Priority>2</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Destination><Bucket>arn:s3lite:replication::secondary</Bucket><StorageClass>REDUCED_REDUNDANCY</StorageClass></Destination><SourceSelectionCriteria><ReplicaModifications><Status>Disabled</Status></ReplicaModifications></SourceSelectionCriteria><ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication></Rule>
        <Rule><Priority>3</Priority><Destination><Bucket>arn:aws:s3:::archive</Bucket></Destination><SourceSelectionCriteria/><DeleteReplication/><ExistingObjectReplication/></Rule>
        </ReplicationConfiguration>"#;
    let config = parse_config(&mut xml.as_bytes()).unwrap();
    let first = &config.rules[0];
    assert_eq!(first.destination.bucket, "archive");
    assert_eq!(first.destination.to_string(), "arn:aws:s3:::archive");
    assert_eq!(first.destination.storage_class, "STANDARD");
    assert!(first.destination.is_valid_storage_class());
    assert_eq!(first.source_selection_criteria.replica_modifications.status, ENABLED);
    assert_eq!(first.delete_replication.status, DISABLED);
    assert!(first.existing_object_replication.is_blank());
    let second = &config.rules[1];
    assert_eq!(second.destination.storage_class, "REDUCED_REDUNDANCY");
    assert!(second.destination.is_valid_storage_class());
    assert_eq!(second.source_selection_criteria.replica_modifications.status, DISABLED);
    assert_eq!(second.delete_replication.status, ENABLED);
    assert_eq!(second.existing_object_replication.status, ENABLED);
    assert!(second.ensure_valid("source", false).is_ok());
    let third = &config.rules[2];
    assert_eq!(third.source_selection_criteria.replica_modifications.status, ENABLED);
    assert_eq!(third.delete_replication.status, DISABLED);
    assert_eq!(third.existing_object_replication.status, DISABLED);
    assert!(third.existing_object_replication.ensure_valid().is_ok());
    let encoded = quick_xml::se::to_string(&config).unwrap();
    assert!(encoded.contains("<Filter><Prefix>reports/</Prefix></Filter>"));
    let restored = parse_config(&mut encoded.as_bytes()).unwrap();
    assert_eq!(restored.rules[0].destination, first.destination);
    assert_eq!(restored.rules[1], config.rules[1]);
    assert!(
        first
            .destination
            .ensure_valid("another-bucket")
            .unwrap_err()
            .to_string()
            .contains("bucket name does not match")
    );
    let empty = Destination::default();
    assert_eq!(
        empty.ensure_valid("archive").unwrap_err().to_string(),
        "invalid destination"
    );
    assert!(SourceSelectionCriteria::default().ensure_valid().is_ok());
    assert_eq!(
        quick_xml::se::to_string(&SourceSelectionCriteria::default()).unwrap(),
        "<SourceSelectionCriteria/>"
    );
}

#[test]
fn replication_xml_rejects_malformed_destinations_and_propagates_read_errors() {
    for (body, diagnostic) in [
        (
            "<Destination><Bucket>archive</Bucket></Destination>",
            "invalid destination",
        ),
        (
            "<Destination><Bucket>arn:aws:s3:::archive</Bucket><StorageClass>GLACIER</StorageClass></Destination>",
            "unknown storage class",
        ),
        (
            "<Destination><Bucket>arn:aws:s3:::archive</Bucket><Bucket>arn:aws:s3:::other</Bucket></Destination>",
            "duplicate field",
        ),
        (
            "<DeleteReplication><Status>Enabled</Status><Status>Disabled</Status></DeleteReplication>",
            "duplicate field",
        ),
        (
            "<ExistingObjectReplication><Status>Enabled</Status><Status>Disabled</Status></ExistingObjectReplication>",
            "duplicate field",
        ),
        (
            "<SourceSelectionCriteria><ReplicaModifications/><ReplicaModifications/></SourceSelectionCriteria>",
            "duplicate field",
        ),
    ] {
        let xml = format!("<ReplicationConfiguration><Rule>{body}</Rule></ReplicationConfiguration>");
        let error = parse_config(&mut xml.as_bytes()).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{error}");
    }
    assert!(parse_config(&mut b"<ReplicationConfiguration><Rule>".as_slice()).is_err());
    struct Unreadable;
    impl Read for Unreadable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("replication rules unavailable"))
        }
    }
    assert_eq!(
        parse_config(&mut Unreadable).unwrap_err().to_string(),
        "replication rules unavailable"
    );
}
