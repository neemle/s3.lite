//! The resync status of a peer as it is kept in the system bucket: what is written is read back, and a record with a header
//! or a body that is not ours is refused with its reason.
use s3lite_services::cmd::*;
use s3lite_testkit::services_server::TestServer;

async fn written(objects: &std::sync::Arc<dyn s3lite_ports::cmd::ObjectLayer>, id: &str, bytes: &[u8]) {
    save_config(&GLOBAL_CONTEXT, objects, &get_sr_resync_file_path(id), bytes).await.unwrap();
}

fn header(format: u16, version: u16) -> Vec<u8> {
    [format.to_le_bytes(), version.to_le_bytes()].concat()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_resync_status_of_a_peer_is_read_back_and_a_record_that_is_not_ours_is_refused() {
    let server = TestServer::start("resync-meta").await;
    let objects = server.objects();

    let status = SiteResyncStatus { depl_id: "peer-ok".to_string(), version: 1, ..Default::default() };
    save_site_resync_metadata(&status, &objects).await.unwrap();
    assert_eq!(load_site_resync_metadata(&objects, "peer-ok").await.unwrap().depl_id, "peer-ok");

    written(&objects, "peer-empty", b"").await;
    assert!(load_site_resync_metadata(&objects, "peer-empty").await.is_err(), "an empty record is no record");
    written(&objects, "peer-short", &[1, 0, 1]).await;
    assert!(load_site_resync_metadata(&objects, "peer-short").await.unwrap_err().to_string().contains("no data"));
    written(&objects, "peer-format", &[header(9, 1), vec![0xC0]].concat()).await;
    assert!(load_site_resync_metadata(&objects, "peer-format").await.unwrap_err().to_string().contains("unknown format"));
    written(&objects, "peer-version", &[header(1, 9), vec![0xC0]].concat()).await;
    assert!(load_site_resync_metadata(&objects, "peer-version").await.unwrap_err().to_string().contains("unknown version"));
    written(&objects, "peer-body", &[header(1, 1), vec![0xC1]].concat()).await;
    assert!(load_site_resync_metadata(&objects, "peer-body").await.is_err(), "a body that is no msgpack");

    let other = SiteResyncStatus { depl_id: "peer-other".to_string(), version: 7, ..Default::default() };
    save_site_resync_metadata(&other, &objects).await.unwrap();
    assert!(load_site_resync_metadata(&objects, "peer-other").await.unwrap_err().to_string().contains("unexpected resync meta version"));
    assert!(load_site_resync_metadata(&objects, "peer-never-written").await.is_err());
}
