//! The Veeam SOS API objects every bucket answers for: the system document and the capacity of the bucket.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef};
use s3lite_ports::ports::object::ReadRequest;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo};
use s3lite_testkit::services_server::TestServer;
use tokio::io::AsyncReadExt;

const SYSTEM: &str = ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/system.xml";
const CAPACITY: &str = ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/capacity.xml";

async fn read(server: &TestServer, bucket: &str, object: &str, range: Option<HTTPRangeSpec>) -> anyhow::Result<(ObjectInfo, String)> {
    let request = ReadRequest { rs: range, headers: Default::default() };
    let mut reader = server.objects().get_object_n_info(&Ctx::background(), ObjectRef::new(bucket, object), request, ObjectOptions::default()).await?;
    let mut text = String::new();
    reader.reader.read_to_string(&mut text).await?;
    Ok((reader.obj_info.clone(), text))
}

fn tag_value(document: &str, tag: &str) -> i64 {
    let start = document.find(&format!("<{tag}>")).unwrap_or_else(|| panic!("no <{tag}> in {document}")) + tag.len() + 2;
    let end = start + document[start..].find('<').unwrap();
    document[start..end].parse().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_system_document_names_the_protocol_and_what_the_server_supports() {
    let server = TestServer::start("veeam-system").await;
    server.make_bucket("backups").await;
    let (info, document) = read(&server, "backups", SYSTEM, None).await.unwrap();
    assert_eq!((info.content_type.as_str(), info.size as usize), ("application/xml", document.len()));
    assert!(document.contains("<ProtocolVersion>"), "{document}");
    assert!(document.contains("<CapacityInfo>true</CapacityInfo>"), "{document}");
    assert!(document.contains("<UploadSessions>false</UploadSessions>"), "{document}");
    assert_eq!(tag_value(&document, "KbBlockSize"), 4096);
    let head = server.objects().get_object_info(&Ctx::background(), "backups", SYSTEM, ObjectOptions::default()).await.unwrap();
    assert_eq!((head.size, head.e_tag.clone()), (info.size, info.e_tag.clone()), "the head answers what the read does");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_range_of_the_document_is_served() {
    let server = TestServer::start("veeam-range").await;
    server.make_bucket("backups").await;
    let (_, whole) = read(&server, "backups", SYSTEM, None).await.unwrap();
    let range = HTTPRangeSpec { is_suffix_length: false, start: 5, end: 14 };
    let (_, part) = read(&server, "backups", SYSTEM, Some(range)).await.unwrap();
    assert_eq!(part, whole[5..15]);
    let beyond = HTTPRangeSpec { is_suffix_length: false, start: 1 << 20, end: (1 << 20) + 5 };
    assert!(read(&server, "backups", SYSTEM, Some(beyond)).await.is_err(), "a range past the end of the document");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_capacity_is_what_the_drives_can_hold_without_a_quota() {
    let server = TestServer::start("veeam-capacity").await;
    server.make_bucket("backups").await;
    let (_, document) = read(&server, "backups", CAPACITY, None).await.unwrap();
    let (capacity, available, used) = (tag_value(&document, "Capacity"), tag_value(&document, "Available"), tag_value(&document, "Used"));
    assert!(capacity > 0, "{document}");
    assert_eq!((used, available), (0, capacity - used));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_capacity_of_a_bucket_with_a_quota_is_the_quota() {
    let server = TestServer::start("veeam-quota").await;
    server.make_bucket("backups").await;
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata");
    metadata.update(&Ctx::background(), "backups", "quota.json", br#"{"quota":1048576,"quotatype":"hard"}"#.to_vec()).await.unwrap();
    let (_, document) = read(&server, "backups", CAPACITY, None).await.unwrap();
    assert_eq!(tag_value(&document, "Capacity"), 1_048_576, "{document}");
    assert_eq!(tag_value(&document, "Available"), 1_048_576);
}

#[tokio::test(flavor = "multi_thread")]
async fn other_objects_are_not_answered_by_the_sos_api() {
    let server = TestServer::start("veeam-other").await;
    server.make_bucket("backups").await;
    server.put_object("backups", "plain", b"data").await;
    let (_, body) = read(&server, "backups", "plain", None).await.unwrap();
    assert_eq!(body, "data");
    assert!(read(&server, "backups", ".system-d26a9498-cb7c-4a87-a44a-8ae204f5ba6c/other.xml", None).await.is_err());
}
