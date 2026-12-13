//! The stored site replication state, byte for byte. The two documents are state files of the compatibility bed, as the
//! original server wrote them when it set up two sites and when it then changed the second peer.
use super::err_sr::get_sr_state_file_path;
use super::world_tests::World;
use crate::{GLOBAL_CONTEXT, SrStateData, read_config};

const ADDED_BY_ORIGINAL: &str = concat!(
    r#"{"version":1,"srState":{"name":"siteA","#,
    r#""peers":{"dc3d080b-7cc5-4e51-a94a-4707f3d38161":{"endpoint":"https://127.0.0.1:9200","name":"siteA","#,
    r#""deploymentID":"dc3d080b-7cc5-4e51-a94a-4707f3d38161","sync":"","#,
    r#""defaultbandwidth":{"bandwidthLimitPerBucket":0,"set":false,"updatedAt":"0001-01-01T00:00:00Z"},"#,
    r#""replicate-ilm-expiry":false},"#,
    r#""dc9017d1-6ab1-49c5-b460-13c9a48d7fd3":{"endpoint":"https://127.0.0.1:9300","name":"siteB","#,
    r#""deploymentID":"dc9017d1-6ab1-49c5-b460-13c9a48d7fd3","sync":"","#,
    r#""defaultbandwidth":{"bandwidthLimitPerBucket":0,"set":false,"updatedAt":"0001-01-01T00:00:00Z"},"#,
    r#""replicate-ilm-expiry":false}},"serviceAccountAccessKey":"site-replicator-0","#,
    r#""updatedAt":"2026-12-12T17:18:05.61251941Z"}}"#,
);
const EDITED_BY_ORIGINAL: &str = concat!(
    r#"{"version":1,"srState":{"name":"siteA","#,
    r#""peers":{"077c2827-5dc8-41fd-aac8-e5be317250dc":{"endpoint":"https://127.0.0.1:9300","name":"siteB","#,
    r#""deploymentID":"077c2827-5dc8-41fd-aac8-e5be317250dc","sync":"enable","#,
    r#""defaultbandwidth":{"bandwidthLimitPerBucket":2000000000,"set":true,"#,
    r#""updatedAt":"2026-12-12T17:18:39.729438054Z"},"replicate-ilm-expiry":false},"#,
    r#""604a7686-6e72-46bd-8c42-810a4b72f684":{"endpoint":"https://127.0.0.1:9200","name":"siteA","#,
    r#""deploymentID":"604a7686-6e72-46bd-8c42-810a4b72f684","sync":"","#,
    r#""defaultbandwidth":{"bandwidthLimitPerBucket":0,"set":false,"updatedAt":"0001-01-01T00:00:00Z"},"#,
    r#""replicate-ilm-expiry":false}},"serviceAccountAccessKey":"site-replicator-0","#,
    r#""updatedAt":"2026-12-12T17:18:39.729442821Z"}}"#,
);

fn read_and_written_again(stored: &str) -> String {
    let state: SrStateData = serde_json::from_str(stored).expect("the state document");
    String::from_utf8(state.to_stored().expect("the state encodes")).expect("JSON is UTF-8")
}

#[test]
fn a_state_the_original_server_wrote_is_written_back_byte_for_byte() {
    for stored in [ADDED_BY_ORIGINAL, EDITED_BY_ORIGINAL] {
        assert_eq!(read_and_written_again(stored), stored);
    }
}

#[test]
fn the_peers_are_written_in_the_order_of_their_ids_with_html_characters_escaped() {
    let mut state = SrStateData::default();
    state.sr_state.name = "a<&>b".to_string();
    for id in ["e", "c", "a", "d", "b"] {
        state.sr_state.peers.insert(id.to_string(), Default::default());
    }
    let written = String::from_utf8(state.to_stored().expect("the state encodes")).expect("JSON is UTF-8");
    assert!(written.contains(r#""name":"a\u003c\u0026\u003eb""#), "{written}");
    let at = ["a", "b", "c", "d", "e"].map(|id| written.find(&format!(r#""{id}":{{"#)).expect("the peer is written"));
    assert!(at.is_sorted(), "{written}");
}

#[tokio::test]
async fn the_state_saved_to_the_drives_has_html_characters_escaped_and_the_peers_in_order() {
    let world = World::new().await;
    world.join(&[("a<&>b", "zulu", "https://zulu.example"), ("Dublin", "alpha", "https://dublin.example")]).await;
    let read = read_config(&GLOBAL_CONTEXT, &world.layer, &get_sr_state_file_path()).await;
    let stored = read.expect("the state is on the drives");
    let stored = String::from_utf8(stored).expect("JSON is UTF-8");
    assert!(stored.contains(r#""name":"a\u003c\u0026\u003eb""#), "{stored}");
    let at = ["alpha", "local", "zulu"].map(|id| stored.find(&format!(r#""{id}":{{"#)).expect("the peer is written"));
    assert!(at.is_sorted(), "{stored}");
}
