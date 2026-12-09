use super::*;

const SUSPENDED: &str = "<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";

/// A bucket whose versioning was suspended after it held objects: they have versions of their own and a null one.
fn suspended() -> Seed {
    after(
        Start::Versioned,
        vec![
            Box::new(|name| Req::put(name).query("versioning", "").body(SUSPENDED)),
            Box::new(|name| Req::put(&format!("{name}/null-version")).body("written while suspended")),
            Box::new(|name| Req::put(&format!("{name}/dir/")).body("")),
        ],
    )
}

/// A versioned bucket that holds a delete marker over an object, and a directory object.
pub(crate) fn with_marker() -> Seed {
    after(
        Start::Versioned,
        vec![Box::new(|name| Req::delete(&format!("{name}/obj"))), Box::new(|name| Req::put(&format!("{name}/dir/")).body(""))],
    )
}

pub(crate) fn delete_variants() -> Vec<Case> {
    const MANY_WITH_DIRECTORY: &str = "<Delete><Object><Key>dir/</Key></Object><Object><Key>obj</Key></Object><Object><Key>null-version</Key><VersionId>null</VersionId></Object><Object><Key>other</Key><VersionId>not-an-id</VersionId></Object><Object><Key>other</Key><VersionId>00000000-0000-0000-0000-000000000000</VersionId></Object></Delete>";
    const EMPTY: &str = "<Delete></Delete>";
    const DIRECTORY_VERSION: &str = "<Delete><Object><Key>dir/</Key><VersionId>null</VersionId></Object><Object><Key>dir/</Key><VersionId>00000000-0000-0000-0000-000000000000</VersionId></Object></Delete>";
    let many = |document: &'static str| move |name: &str| Req::post(name).query("delete", "").body(document).with_md5();
    vec![
        case("delete when versioning is suspended", suspended(), |name| Req::delete(&format!("{name}/null-version"))),
        case("delete a directory object when versioning is suspended", suspended(), |name| Req::delete(&format!("{name}/dir/"))),
        case("delete a version when versioning is suspended", suspended(), |name| Req::delete(&format!("{name}/obj")).query("versionId", "null")),
        case("delete many when versioning is suspended", suspended(), many(MANY_WITH_DIRECTORY)),
        case("delete a delete marker", with_marker(), |name| Req::delete(&format!("{name}/obj"))),
        case("delete over a delete marker with a condition", with_marker(), |name| Req::delete(&format!("{name}/obj")).header("if-match", "*")),
        case("delete with a condition that cannot hold", sources(), |name| Req::delete(&format!("{name}/plain.txt")).header("if-match", "\"0123456789abcdef0123456789abcdef\"")),
        case("delete with a condition that holds", sources(), |name| Req::delete(&format!("{name}/plain.txt")).header("if-match", "*")),
        case("delete a customer key object with a condition", sources(), |name| Req::delete(&format!("{name}/sealed")).header("if-match", "\"0123456789abcdef0123456789abcdef\"")),
        case("delete a key that is not an object", sources(), |name| Req::delete(&format!("{name}/absent/"))),
        case("delete a version that is not an id", sources(), |name| Req::delete(&format!("{name}/plain.txt")).query("versionId", "not-an-id")),
        case("delete with a force header", sources(), |name| Req::delete(&format!("{name}/prefix/")).header("x-s3lite-force-delete", "true")),
        case("delete with a force header on a locked bucket", sources_in(Start::Locked), |name| Req::delete(&format!("{name}/prefix/")).header("x-s3lite-force-delete", "true")),
        case("delete with a force header that is not a switch", sources(), |name| Req::delete(&format!("{name}/prefix/")).header("x-s3lite-force-delete", "maybe")),
        case("delete a locked object", sources_in(Start::Locked), |name| Req::delete(&format!("{name}/obj"))),
        case("delete a locked version", sources_in(Start::Locked), |name| Req::delete(&format!("{name}/obj")).query("versionId", "null")),
        case("delete with a mode of the bypass that is not valid", sources_in(Start::Locked), |name| Req::delete(&format!("{name}/obj")).header("x-amz-bypass-governance-retention", "sometimes")),
        case("delete many with directories", with_marker(), many(MANY_WITH_DIRECTORY)),
        case("delete many directory versions", with_marker(), many(DIRECTORY_VERSION)),
        case("delete many without objects", sources(), many(EMPTY)),
        case("delete many with a document that is not valid", sources(), many("<Delete><Object>")),
        case("delete many with more objects than allowed", sources(), |name| {
            let objects = (0..1001).map(|index| format!("<Object><Key>k{index}</Key></Object>")).collect::<String>();
            Req::post(name).query("delete", "").body(format!("<Delete>{objects}</Delete>")).with_md5()
        }),
        case("delete many over markers", with_marker(), many("<Delete><Object><Key>obj</Key></Object><Object><Key>other</Key></Object></Delete>")),
        case("delete many from a locked bucket", sources_in(Start::Locked), many("<Delete><Object><Key>obj</Key></Object><Object><Key>obj</Key><VersionId>null</VersionId></Object></Delete>")),
        case("delete many from a locked bucket with the bypass", sources_in(Start::Locked), |name| {
            Req::post(name).query("delete", "").header("x-amz-bypass-governance-retention", "true").body("<Delete><Object><Key>obj</Key><VersionId>null</VersionId></Object></Delete>").with_md5()
        }),
        case("delete many from a bucket that is not there", started(Start::Nothing), many("<Delete><Object><Key>obj</Key></Object></Delete>")),
        case("delete many as a replica", sources(), |name| {
            with_headers(Req::post(name).query("delete", ""), REPLICA).body("<Delete><Object><Key>plain.txt</Key></Object></Delete>").with_md5()
        }),
    ]
}

pub(crate) fn list_variants() -> Vec<Case> {
    let list = |headers: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            let mut request = Req::get(name);
            for (query, value) in headers {
                request = request.query(query, value);
            }
            request
        }
    };
    vec![
        case("list a prefix that is not valid", sources(), list(&[("prefix", "a//b")])),
        case("list a prefix of dots", sources(), list(&[("prefix", "../..")])),
        case("list a prefix of a control character", sources(), list(&[("prefix", "a\u{1}b")])),
        case("list v1 with a marker", sources(), list(&[("marker", "managed"), ("max-keys", "2"), ("delimiter", "/")])),
        case("list v1 with an encoding", sources(), list(&[("encoding-type", "url"), ("prefix", "p"), ("delimiter", "l")])),
        case("list v1 with an encoding that is not known", sources(), list(&[("encoding-type", "base64")])),
        case("list v1 with no keys", sources(), list(&[("max-keys", "0")])),
        case("list v1 with a number of keys that is not valid", sources(), list(&[("max-keys", "-1")])),
        case("list v1 with a number of keys that is too large", sources(), list(&[("max-keys", "100000")])),
        case("list v1 with a number of keys that is not a number", sources(), list(&[("max-keys", "many")])),
        case("list v2 with a token", sources(), list(&[("list-type", "2"), ("max-keys", "1"), ("continuation-token", "not-a-token")])),
        case("list v2 from a key", sources(), list(&[("list-type", "2"), ("start-after", "k"), ("fetch-owner", "true")])),
        case("list the versions of objects that were written without versioning", sources_in(Start::Bucket), list(&[("versions", ""), ("max-keys", "2")])),
        case("list the versions of objects that were written without versioning from a key", sources_in(Start::Bucket), list(&[("versions", ""), ("key-marker", "a"), ("version-id-marker", "null"), ("max-keys", "3")])),
        case("list v2 of a type that is not known", sources(), list(&[("list-type", "3")])),
        case("list v2 with an encoding", sources(), list(&[("list-type", "2"), ("encoding-type", "url"), ("delimiter", "/"), ("prefix", "s")])),
        case("list v2 of encrypted objects", sources(), list(&[("list-type", "2"), ("prefix", "sealed")])),
        case("list v2 of objects of the key service", sources(), list(&[("list-type", "2"), ("prefix", "kms")])),
        case("list versions with markers", sources(), list(&[("versions", ""), ("key-marker", "managed"), ("version-id-marker", "00000000-0000-0000-0000-000000000000")])),
        case("list versions with a marker that is not an id", sources(), list(&[("versions", ""), ("key-marker", "managed"), ("version-id-marker", "not-an-id")])),
        case("list versions with an id of a marker and no key", sources(), list(&[("versions", ""), ("version-id-marker", "null")])),
        case("list versions with a delimiter", sources(), list(&[("versions", ""), ("delimiter", "e"), ("encoding-type", "url")])),
        case("list versions over markers", with_marker(), list(&[("versions", "")])),
        case("list versions of objects written while suspended", suspended(), list(&[("versions", "")])),
        case("list versions of encrypted objects", sources(), list(&[("versions", ""), ("prefix", "sealed")])),
        case("list uploads with markers", upload_with("big", NONE, Some(NONE)), list(&[("uploads", ""), ("key-marker", "a"), ("upload-id-marker", "b"), ("delimiter", "/"), ("encoding-type", "url")])),
        case("list uploads with a prefix and a delimiter", upload_with("a/big", NONE, Some(NONE)), list(&[("uploads", ""), ("prefix", "a"), ("delimiter", "/")])),
        case("list uploads of an encrypted upload", upload_with("big", SSE_S3, Some(NONE)), list(&[("uploads", "")])),
        case("list uploads of a customer key upload", upload_with("big", SSEC, Some(SSEC)), list(&[("uploads", "")])),
        case("list parts after a part", upload_with("big", NONE, Some(NONE)), |name| Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name)).query("part-number-marker", "1").query("max-parts", "5").query("encoding-type", "url")),
        case("list parts with a number that is not valid", upload_with("big", NONE, Some(NONE)), |name| Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name)).query("max-parts", "-3")),
        case("list the parts of an encrypted upload", upload_with("big", SSE_S3, Some(NONE)), |name| Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name))),
        case("list the parts of an upload that is not there", started(Start::Bucket), |name| Req::get(&format!("{name}/big")).query("uploadId", "nosuchupload")),
        case("list the buckets", started(Start::Bucket), |_| Req::get("")),
        case("list the buckets with a prefix", started(Start::Bucket), |_| Req::get("").query("prefix", "a").query("max-buckets", "1").query("continuation-token", "a")),
        case("list the buckets with a number that is not valid", started(Start::Bucket), |_| Req::get("").query("max-buckets", "-1")),
    ]
}

#[test]
fn the_deletes_and_the_lists_survive_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(delete_variants(), &[0]).await;
        site.all_methods(list_variants(), &[0]).await;
    });
}

#[test]
fn the_deletes_and_the_lists_survive_a_failing_call() {
    run(async {
        let site = site().await;
        site.all_calls(delete_variants()).await;
        site.all_calls(list_variants()).await;
    });
}

#[test]
fn the_deletes_and_the_lists_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        let site = site_with(Setup { compression: true, ..Setup::full() }).await;
        site.all_calls(delete_variants()).await;
        site.all_calls(list_variants()).await;
    });
}
