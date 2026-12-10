use super::*;

#[tokio::test]
async fn site_administration_calls_carry_the_peer_identity_and_bucket_metadata() {
    let peer = Peer::default();
    let client = peer_client(&peer);
    let info = admin_types::PeerInfo {
        endpoint: ENDPOINT.into(),
        deployment_id: "west".into(),
        name: "backup".into(),
        ..Default::default()
    };
    let at = Timestamp::from_secs_nanos(1_700_000_000, 37);
    let peers = HashMap::from([("west".into(), info.clone())]);
    let join = admin_types::SRPeerJoinReq {
        svc_acct_access_key: ACCESS_KEY.into(),
        svc_acct_secret_key: SECRET.into(),
        svc_acct_parent: "root".into(),
        peers: peers.clone(),
        updated_at: at,
    };
    client.join(&join).await.unwrap();
    client.edit_peer(&info).await.unwrap();
    client
        .edit_state(&admin_types::SRStateEditReq { peers, updated_at: at })
        .await
        .unwrap();
    client
        .remove_peer(&admin_types::SRRemoveReq {
            requesting_dep_id: "east".into(),
            site_names: vec!["backup".into()],
            remove_all: false,
        })
        .await
        .unwrap();
    let options = HashMap::from([("forceCreate".into(), "true".into())]);
    client
        .bucket_ops("records", admin_types::MAKE_WITH_VERSIONING_BKT_OP, Some(&options))
        .await
        .unwrap();
    let metadata = admin_types::SRBucketMeta {
        bucket: "records".into(),
        type_: "quota".into(),
        quota: br#"{"size":1024,"type":"hard"}"#.to_vec(),
        updated_at: at,
        ..Default::default()
    };
    client.replicate_bucket_meta(metadata.clone()).await.unwrap();

    let writes = peer.writes.lock();
    let [
        Write::Join(joined),
        Write::Edit(edited),
        Write::EditState(state),
        Write::Remove(remove),
        Write::Bucket(bucket),
        Write::Metadata(copied),
    ] = writes.as_slice()
    else {
        panic!("the calls reached unexpected gRPC methods: {writes:?}");
    };
    assert_eq!(join_from_pb(joined.clone()), join);
    assert_eq!(peer_info_from_pb(edited.clone()), info);
    assert_eq!(state.peers["west"].deployment_id, "west");
    assert_eq!(time_from_pb(state.updated_at), at);
    assert_eq!(remove.requesting_deployment_id, "east");
    assert_eq!(remove.site_names, ["backup"]);
    assert!(!remove.remove_all);
    assert_eq!(
        (bucket.bucket.as_str(), bucket.operation.as_str()),
        ("records", "make-with-versioning")
    );
    assert!(bucket.force_create);
    assert_eq!(*copied, metadata);
}

#[tokio::test]
async fn site_reads_decode_reports_and_propagate_the_peers_diagnostic() {
    let peer = Peer::default();
    let client = peer_client(&peer);
    assert_eq!(client.info().await.unwrap().deployment_id, "west");
    let options = admin_types::SRStatusOptions {
        buckets: true,
        show_deleted: true,
        ..Default::default()
    };
    let report = client.meta_info(&options).await.unwrap();
    assert_eq!(report.name, "west");
    assert!(report.enabled);
    assert_eq!(
        client.idp_settings().await.unwrap(),
        admin_types::IDPSettings::default()
    );
    let revisions = client.iam_revisions(None).await.unwrap();
    assert_eq!((revisions.version, revisions.node.as_str()), (1, "west"));
    assert!(revisions.errors.is_empty());
    let batch = IamRevisionBatch {
        version: IAM_REVISION_PROTOCOL,
        items: vec![IamReplicationItem {
            sriam_item: admin_types::SRIAMItem {
                type_: admin_types::SRIAM_ITEM_POLICY.into(),
                name: "backup-reader".into(),
                updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0),
                ..Default::default()
            },
            ..Default::default()
        }],
    };
    assert_eq!(
        client.iam_revisions(Some(&batch)).await.unwrap().errors,
        ["revision is older than the stored one"]
    );

    let error = client
        .remove_peer(&admin_types::SRRemoveReq::default())
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "site removal requires a name");
}

#[tokio::test]
async fn site_network_measurement_translates_durations_and_preserves_stream_chunks() {
    let peer = Peer::default();
    let client = peer_client(&peer);
    let report = client.net_perf(Duration::from_secs(2)).await.unwrap();
    assert_eq!((report.endpoint.as_str(), report.total_conn), (ENDPOINT, 4));
    assert_eq!((report.tx, report.tx_total_duration), (128, Duration::from_secs(2)));
    assert_eq!((report.rx, report.rx_total_duration), (64, Duration::from_millis(1250)));
    assert!(report.error.is_empty());

    let transport = sitepb::Signed::new(sitepb::routes(peer.clone()), ACCESS_KEY, "stale-replication-key").unwrap();
    let stale_client = SiteClient { rpc: pb::site_client::SiteClient::new(transport), endpoint: ENDPOINT.into() };
    assert_eq!(stale_client.net_perf(Duration::from_secs(2)).await.unwrap_err().to_string(), "bad token");

    let bytes = [Bytes::from_static(b"first block"), Bytes::from_static(b"last block")];
    client
        .dev_null(futures::stream::iter(bytes.clone().map(|data| pb::Chunk { data })))
        .await
        .unwrap();
    assert_eq!(*peer.writes.lock(), [Write::Chunks(bytes.to_vec())]);
}
