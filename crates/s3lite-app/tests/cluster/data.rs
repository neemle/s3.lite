//! The life of objects across the two nodes: multipart uploads, versions, listings, removal and the healing of a copy
//! one node lost.
use crate::admin::Node;
use crate::calls::client;
use crate::probe::wait_until;
use crate::server::TempDir;
use s3lite_api::s3_client as s3c;
use std::time::Duration;

const PARTS: &str = "<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";
const DELETE_BOTH: &str = "<Delete><Object><Key>one</Key></Object><Object><Key>two</Key></Object></Delete>";

pub async fn exercise(node: &Node<'_>, peer: &Node<'_>, directory: &TempDir) {
    node.s3_done(200, "PUT", "/data", "").await;
    node.s3_done(200, "PUT", "/data?versioning", PARTS).await;
    multipart(node, peer).await;
    listings(node, peer).await;
    healed(node, peer, directory).await;
    removed(node, peer).await;
}

async fn multipart(node: &Node<'_>, peer: &Node<'_>) {
    // letters, so that the text of a reply is its bytes; the period does not divide the part size
    let content: Vec<u8> = (b'a'..=b'w').cycle().take(11 << 20).collect();
    let body = std::io::Cursor::new(content.clone());
    let upload = s3c::ObjectUpload::new("data", "big", body, content.len() as i64);
    let options = s3c::PutObjectOptions {
        part_size: 5 << 20,
        ..Default::default()
    };
    let writer = client(node.address);
    writer.put_object(&(), upload, options).await.expect("stored in parts");
    let part = peer.s3_done(206, "GET", "/data/big?partNumber=3", "").await;
    assert!(part.as_bytes() == &content[10 << 20..], "the third part");
    let whole = peer.s3_done(200, "GET", "/data/big", "").await;
    assert!(whole.as_bytes() == content.as_slice(), "the whole object");
    let begun = node.s3_done(200, "POST", "/data/left?uploads", "").await;
    let id = between(&begun, "<UploadId>", "</UploadId>");
    let listed = peer.s3_done(200, "GET", "/data?uploads&prefix=left", "").await;
    assert!(listed.contains("<Key>left</Key>"), "{listed}");
    peer.s3_done(204, "DELETE", &format!("/data/left?uploadId={id}"), "")
        .await;
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> &'a str {
    let after = text.split_once(open).map(|(_, rest)| rest);
    let inside = after.and_then(|rest| rest.split_once(close));
    inside.unwrap_or_else(|| panic!("no {open} in {text}")).0
}

async fn listings(node: &Node<'_>, peer: &Node<'_>) {
    for name in ["one", "two"] {
        node.s3_done(200, "PUT", &format!("/data/{name}"), "first").await;
        node.s3_done(200, "PUT", &format!("/data/{name}"), "second").await;
    }
    let listed = peer.s3_done(200, "GET", "/data?list-type=2", "").await;
    for key in ["<Key>big</Key>", "<Key>one</Key>", "<Key>two</Key>"] {
        assert!(listed.contains(key), "{listed}");
    }
    let versions = peer.s3_done(200, "GET", "/data?versions&prefix=one", "").await;
    assert_eq!(versions.matches("<Version>").count(), 2, "{versions}");
}

/// The copy of an object on a drive of the second node is removed and healing through the first node brings it back.
async fn healed(node: &Node<'_>, peer: &Node<'_>, directory: &TempDir) {
    let copy = std::path::PathBuf::from(directory.join("drive2"))
        .join("data")
        .join("one");
    std::fs::remove_dir_all(&copy).expect("the copy of the object");
    let options = "{\"recursive\":true,\"scanMode\":2}";
    node.done("POST", "/heal/data?forceStart=true", options).await;
    let back = || async { copy.join("xl.meta").is_file() };
    wait_until("the lost copy is healed", Duration::from_secs(120), back).await;
    // without the copies of the first node a read needs both drives of the second, the healed one among them
    for drive in ["drive0", "drive1"] {
        let other = std::path::PathBuf::from(directory.join(drive)).join("data").join("one");
        std::fs::remove_dir_all(other).expect("a copy on the first node");
    }
    assert_eq!(peer.s3_done(200, "GET", "/data/one", "").await, "second");
}

async fn removed(node: &Node<'_>, peer: &Node<'_>) {
    let marked = node.s3_done(200, "POST", "/data?delete", DELETE_BOTH).await;
    assert_eq!(
        marked.matches("<DeleteMarker>true</DeleteMarker>").count(),
        2,
        "{marked}"
    );
    let gone = peer.s3("GET", "/data/one", "").await;
    assert_eq!(gone.0, 404, "{}", gone.1);
    node.s3_done(200, "PUT", "/short-lived", "").await;
    peer.s3_done(204, "DELETE", "/short-lived", "").await;
    let missing = node.s3("HEAD", "/short-lived", "").await;
    assert_eq!(missing.0, 404);
}
