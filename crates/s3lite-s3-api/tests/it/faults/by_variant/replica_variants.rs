use super::*;

pub(crate) const REPLICA: Headers = &[
    ("X-S3lite-Source-Replication-Request", "true"),
    ("X-Amz-Bucket-Replication-Status", "REPLICA"),
    ("X-S3lite-Source-Mtime", "2020-01-02T03:04:05.000000006Z"),
    ("X-S3lite-Source-Etag", "5eb63bbbe01eeed093cb22bb8f5acdc3"),
];
const REPLICA_TAGGED: Headers = &[
    ("X-S3lite-Source-Replication-Request", "true"),
    ("X-Amz-Bucket-Replication-Status", "REPLICA"),
    ("X-S3lite-Source-Replication-Tagging-Timestamp", "2031-01-02T03:04:05.000000006Z"),
    ("x-amz-tagging", "a=b"),
];
const REPLICA_LOCKED: Headers = &[
    ("X-S3lite-Source-Replication-Request", "true"),
    ("X-Amz-Bucket-Replication-Status", "REPLICA"),
    ("x-amz-object-lock-mode", "GOVERNANCE"),
    ("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z"),
    ("x-amz-object-lock-legal-hold", "ON"),
    ("X-S3lite-Source-Replication-Retention-Timestamp", "2031-01-02T03:04:05.000000006Z"),
    ("X-S3lite-Source-Replication-LegalHold-Timestamp", "2031-01-02T03:04:05.000000006Z"),
];
const REPLICA_MARKER: Headers = &[
    ("X-S3lite-Source-Replication-Request", "true"),
    ("X-S3lite-Source-DeleteMarker", "true"),
    ("X-S3lite-Source-Mtime", "2022-01-02T03:04:05.000000006Z"),
];
const REPLICA_CHECK: Headers = &[("X-S3lite-Source-Replication-Check", "true")];
const REPLICA_PROXY: Headers = &[("X-S3lite-Source-Proxy-Request", "true")];
const MARKER_ONLY: Headers = &[("X-S3lite-Source-Replication-Request", "yes")];

pub(crate) fn replica_variants() -> Vec<Case> {
    let mut sealed = Vec::from(SSEC);
    sealed.extend_from_slice(REPLICA);
    let sealed: Headers = Box::leak(sealed.into_boxed_slice());
    vec![
        case("put as a replica", sources(), |name| with_headers(Req::put(&format!("{name}/plain.txt")), REPLICA).body("replicated")),
        case("put as a replica over an object with the same tag", sources(), |name| {
            with_headers(Req::put(&format!("{name}/plain.txt")), &[("X-S3lite-Source-Replication-Request", "true"), ("X-Amz-Bucket-Replication-Status", "REPLICA"), ("X-S3lite-Source-Etag", "5eb63bbbe01eeed093cb22bb8f5acdc3")]).body("replicated")
        }),
        case("put as a replica with tags", sources(), |name| with_headers(Req::put(&format!("{name}/tagged")), REPLICA_TAGGED).body("replicated")),
        case("put as a replica under a lock", sources_in(Start::Locked), |name| with_headers(Req::put(&format!("{name}/new")), REPLICA_LOCKED).body("replicated")),
        case("put as a replica with a customer key", sources(), move |name| with_headers(Req::put(&format!("{name}/sealed")), sealed).body("replicated")),
        case("put as a replica with a customer key under a condition", sources(), move |name| with_headers(Req::put(&format!("{name}/sealed")), sealed).header("if-match", "*").body("replicated")),
        case("put as a replica with a customer key under a condition that cannot hold", sources(), move |name| with_headers(Req::put(&format!("{name}/sealed")), sealed).header("if-none-match", "*").body("replicated")),
        case("put as a replica over a delete marker", with_marker(), |name| with_headers(Req::put(&format!("{name}/obj")), REPLICA).body("replicated")),
        case("put as a replica of a managed key", sources(), |name| with_headers(Req::put(&format!("{name}/managed")), &[("X-S3lite-Source-Replication-Request", "true"), ("X-Amz-Bucket-Replication-Status", "REPLICA"), ("x-amz-server-side-encryption", "AES256")]).body("replicated")),
        case("put with the marker of a replica only", sources(), |name| with_headers(Req::put(&format!("{name}/other")), MARKER_ONLY).body("x")),
        case("put with a probe of the replication settings", sources(), |name| with_headers(Req::put(&format!("{name}/probe")), REPLICA_CHECK).body("x")),
        case("put with a proxy request", sources(), |name| with_headers(Req::put(&format!("{name}/proxy")), REPLICA_PROXY).body("x")),
        case("delete as a replica", sources(), |name| with_headers(Req::delete(&format!("{name}/plain.txt")), REPLICA_MARKER)),
        case("delete a marker as a replica", sources(), |name| {
            with_headers(Req::delete(&format!("{name}/plain.txt")), &[("X-S3lite-Source-Replication-Request", "true"), ("X-S3lite-Source-DeleteMarker", "true"), ("X-S3lite-Source-DeleteMarker-Delete", "true")])
        }),
        case("delete with a probe of the replication settings", sources(), |name| with_headers(Req::delete(&format!("{name}/plain.txt")), REPLICA_CHECK)),
        case("copy as a replica", sources(), |name| {
            with_headers(Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/plain.txt")), REPLICA)
        }),
        case("copy a customer key object as a replica", sources(), |name| {
            with_headers(Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/sealed")), REPLICA)
        }),
        case("create an upload as a replica", sources(), |name| with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), REPLICA)),
        case("create an upload as a replica with tags", sources(), |name| with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), REPLICA_TAGGED)),
        case("create an upload as a replica under a lock", sources_in(Start::Locked), |name| with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), REPLICA_LOCKED)),
        case("create an upload with a probe", sources(), |name| with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), REPLICA_CHECK)),
        case("part of an upload of a replica", replica_upload(), |name| {
            with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)), REPLICA).body("some data")
        }),
        case("complete the upload of a replica", replica_upload_with_part(), |name| {
            with_headers(Req::post(&format!("{name}/big")).query("uploadId", &upload_of(name)), REPLICA).body(complete_of(name))
        }),
        case("part of an upload of a replica with a customer key", replica_sealed_upload(), move |name| {
            with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)), sealed).body("some data")
        }),
        case("tag as a replica", sources(), |name| with_headers(Req::put(&format!("{name}/plain.txt")).query("tagging", "").body(TAGS_DOCUMENT), REPLICA_TAGGED)),
        case("delete the tags as a replica", sources(), |name| with_headers(Req::delete(&format!("{name}/tagged")).query("tagging", ""), REPLICA_TAGGED)),
        case("retain as a replica", sources_in(Start::Locked), |name| {
            with_headers(Req::put(&format!("{name}/obj")).query("retention", "").body(RETENTION_DOCUMENT).with_md5(), REPLICA_LOCKED)
        }),
        case("hold as a replica", sources_in(Start::Locked), |name| {
            with_headers(Req::put(&format!("{name}/obj")).query("legal-hold", "").body(HOLD_DOCUMENT).with_md5(), REPLICA_LOCKED)
        }),
        case("read as a replica", sources(), |name| with_headers(Req::get(&format!("{name}/plain.txt")), REPLICA_PROXY)),
        case("read a customer key object as a replica", sources(), |name| with_headers(Req::get(&format!("{name}/sealed")), REPLICA)),
        case("head a customer key object as a replica", sources(), |name| with_headers(Req::head(&format!("{name}/sealed")), REPLICA)),
        case("read attributes of a customer key object as a replica", sources(), |name| {
            with_headers(Req::get(&format!("{name}/sealed")).query("attributes", "").header("x-amz-object-attributes", "ETag,ObjectSize"), REPLICA)
        }),
        case("head a version as a replica", sources(), |name| with_headers(Req::head(&format!("{name}/plain.txt")).query("versionId", "null"), REPLICA)),
        case("head a delete marker as a replica", after(Start::Versioned, vec![Box::new(|name| Req::delete(&format!("{name}/obj")))]), |name| {
            with_headers(Req::head(&format!("{name}/obj")), REPLICA)
        }),
    ]
}

const TAGS_DOCUMENT: &str = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>";
const RETENTION_DOCUMENT: &str = "<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>";
const HOLD_DOCUMENT: &str = "<LegalHold><Status>ON</Status></LegalHold>";

fn replica_upload() -> Seed {
    upload_with("big", REPLICA, None)
}

fn replica_upload_with_part() -> Seed {
    upload_with("big", REPLICA, Some(REPLICA))
}

fn replica_sealed_upload() -> Seed {
    let mut headers = Vec::from(SSEC);
    headers.extend_from_slice(REPLICA);
    let headers: Headers = Box::leak(headers.into_boxed_slice());
    upload_with("big", headers, None)
}

#[test]
fn the_replicas_survive_every_method_of_the_object_layer_failing() {
    run(async {
        site().await.all_methods(replica_variants(), &[0]).await;
    });
}

#[test]
fn the_replicas_survive_a_failing_call() {
    run(async {
        site().await.all_calls(replica_variants()).await;
    });
}

#[test]
fn the_replicas_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        site_with(Setup { compression: true, ..Setup::full() }).await.all_calls(replica_variants()).await;
    });
}
