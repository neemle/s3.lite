//! Every request of the S3 surface run once for each method of the object layer, with every call of that method failing (and with
//! the second call of it failing): the sweeps of `bucket_failing` and `failing_storage` fail the one call of a given number, which
//! leaves out the calls whose context carries no request (the stores of the bucket metadata, the work after the answer). Whatever
//! fails, the reply is a whole S3 reply.
use crate::tests::faults::bucket_failing::{prepare, site, site_with};
use crate::tests::faults::constants::{
    CORS, ENCRYPTION, HOLD, LIFECYCLE, LOCK, NOTIFICATION, PARTS, RETENTION, TAGS, UPLOADS, VERSIONING_ON,
};
use crate::tests::faults::site::Site;
use crate::tests::faults::start::Start;
use crate::tests::{Gateway, Req, Setup, run};
use futures::future::BoxFuture;
use http::StatusCode;

const METHODS: [&str; 31] = [
    "lock_objects", "prepare_copy_object", "make_bucket", "get_bucket_info", "list_buckets", "delete_bucket", "list_objects", "list_objects_v2",
    "list_object_versions", "walk", "get_object_n_info", "get_object_info", "put_object", "copy_object", "delete_object", "delete_objects",
    "transition_object", "restore_transitioned_object", "restore_request", "list_multipart_uploads", "new_multipart_upload", "copy_object_part",
    "put_object_part", "get_multipart_info", "list_object_parts", "abort_multipart_upload", "complete_multipart_upload", "put_object_metadata",
    "put_object_tags", "get_object_tags", "delete_object_tags",
];

pub(super) const SSEC_KEY: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";
pub(super) const SSEC_MD5: &str = "hRasmdxgYDKV3nvbahU1MA==";
const DELETE_MANY: &str = "<Delete><Object><Key>obj</Key></Object><Object><Key>other</Key></Object><Object><Key>absent</Key></Object></Delete>";
const DELETE_VERSIONS: &str = "<Delete><Object><Key>obj</Key><VersionId>null</VersionId></Object><Object><Key>other</Key></Object></Delete>";
const RESTORE: &str = "<RestoreRequest><Days>1</Days></RestoreRequest>";
const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::BUCKET/*"]}]}"#;
const SELECT: &str = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const REPLICATION: &str = "<ReplicationConfiguration><Role>arn:aws:iam::123456789012:role/x</Role><Rule><ID>r</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:aws:s3:::remote</Bucket></Destination></Rule></ReplicationConfiguration>";

pub(super) type Seed = Box<dyn Fn(&'static Gateway, String) -> BoxFuture<'static, ()> + Send + Sync>;
pub(super) type Build = Box<dyn Fn(&str) -> Req + Send + Sync>;

pub(super) struct Case {
    pub(super) what: &'static str,
    pub(super) seed: Seed,
    pub(super) build: Build,
}

pub(super) fn case(what: &'static str, seed: Seed, build: impl Fn(&str) -> Req + Send + Sync + 'static) -> Case {
    Case { what, seed, build: Box::new(build) }
}

pub(super) fn started(start: Start) -> Seed {
    Box::new(move |gateway, name| Box::pin(async move { prepare(gateway, &name, start).await }))
}

/// The bucket of `start`, then the requests `steps` builds, which must all succeed.
pub(super) fn after(start: Start, steps: Vec<Build>) -> Seed {
    let steps = std::sync::Arc::new(steps);
    Box::new(move |gateway, name| {
        let steps = steps.clone();
        Box::pin(async move {
            prepare(gateway, &name, start).await;
            for step in steps.iter() {
                let reply = step(&name).send(gateway).await;
                // a server without TLS or without a key service refuses the encrypted objects of the set up
                let plain = !gateway.state.cells.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst) || gateway.state.cells.cfg.kms.svc_arc().is_err();
                assert!(plain || reply.status.is_success(), "a step of the set up: {}", reply.shown());
            }
        })
    })
}

fn put_config(query: &'static str, document: &'static str, md5: bool) -> Build {
    Box::new(move |name| {
        let request = Req::put(name).query(query, "").body(document);
        if md5 { request.with_md5() } else { request }
    })
}

/// A bucket that holds the configuration of the sub-resource.
fn stored(start: Start, query: &'static str, document: &'static str, md5: bool) -> Seed {
    after(start, vec![put_config(query, document, md5)])
}

fn upload_seed(with_part: bool) -> Seed {
    Box::new(move |gateway, name| {
        Box::pin(async move {
            prepare(gateway, &name, Start::Versioned).await;
            let upload = Req::post(&format!("{name}/big")).query("uploads", "").send(gateway).await;
            let id = upload.element("UploadId").expect("an upload id");
            if with_part {
                let part = Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &id).body("part data").send(gateway).await;
                PARTS.lock().insert(name.clone(), part.header("etag").to_string());
            }
            UPLOADS.lock().insert(name, id);
        })
    })
}

pub(super) fn upload_of(name: &str) -> String {
    UPLOADS.lock().get(name).cloned().unwrap_or_default()
}

pub(super) fn complete_of(name: &str) -> String {
    let etag = PARTS.lock().get(name).cloned().unwrap_or_default();
    format!("<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{etag}</ETag></Part></CompleteMultipartUpload>")
}

impl Site {
    /// The request of the case once for each method failing at its `pass`-th call (0: from the first one on).
    pub(super) async fn each_method(&self, case: &Case, passes: &[usize]) {
        let gateway = self.gateway;
        let cold = self.cold.get();
        for method in METHODS {
            for &pass in passes {
                let name = gateway.bucket_name("method");
                (case.seed)(gateway, name.clone()).await;
                if cold {
                    let metadata = gateway.state.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
                    metadata.remove_entries(&[name.clone()]);
                }
                self.faulty.fail_after(method, pass);
                let reply = (case.build)(&name).send(gateway).await;
                self.faulty.heal(method);
                assert!(reply.status.is_success() || reply.status.is_redirection() || reply.body.is_empty() || !reply.error_code().is_empty(), "{} with {method} failing: {}", case.what, reply.shown());
            }
        }
    }

    /// The request of the case once for each storage call it makes, with that call failing.
    pub(super) async fn each_call(&self, case: &Case) {
        let gateway = self.gateway;
        let current = parking_lot::Mutex::new(String::new());
        let replies = self
            .faulty
            .sweep(
                || {
                    let name = gateway.bucket_name("call");
                    *current.lock() = name.clone();
                    (case.seed)(gateway, name)
                },
                || {
                    let request = (case.build)(&current.lock());
                    request.send(gateway)
                },
            )
            .await;
        for reply in replies {
            assert!(reply.status.is_success() || reply.status.is_redirection() || reply.body.is_empty() || !reply.error_code().is_empty(), "{}: {}", case.what, reply.shown());
        }
    }

    pub(super) async fn all_calls(&self, cases: Vec<Case>) {
        for case in &cases {
            self.each_call(case).await;
        }
    }

    pub(super) async fn all_methods(&self, cases: Vec<Case>, passes: &[usize]) {
        for case in &cases {
            self.each_method(case, passes).await;
        }
    }
}

pub(super) fn bucket_cases() -> Vec<Case> {
    let mut cases = vec![
        case("create bucket", started(Start::Nothing), |name| Req::put(name)),
        case("create locked bucket", started(Start::Nothing), |name| Req::put(name).header("x-amz-bucket-object-lock-enabled", "true")),
        case("create bucket with a location", started(Start::Nothing), |name| {
            Req::put(name).body("<CreateBucketConfiguration><LocationConstraint>us-east-1</LocationConstraint></CreateBucketConfiguration>")
        }),
        case("delete bucket", started(Start::Bucket), |name| Req::delete(name)),
        case("delete a versioned bucket", started(Start::Versioned), |name| Req::delete(name)),
        case("delete a bucket and force it", started(Start::Versioned), |name| Req::delete(name).header("x-s3lite-force-delete", "true")),
        case("head bucket", started(Start::Bucket), |name| Req::head(name)),
        case("list buckets", started(Start::Bucket), |_| Req::get("")),
        case("bucket location", started(Start::Bucket), |name| Req::get(name).query("location", "")),
        case("bucket acl", started(Start::Bucket), |name| Req::get(name).query("acl", "")),
        case("bucket website", started(Start::Bucket), |name| Req::get(name).query("website", "")),
        case("bucket logging", started(Start::Bucket), |name| Req::get(name).query("logging", "")),
        case("put versioning", started(Start::Bucket), |name| Req::put(name).query("versioning", "").body(VERSIONING_ON)),
        case("suspend versioning", started(Start::Versioned), |name| {
            Req::put(name).query("versioning", "").body("<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>")
        }),
        case("suspend versioning of a locked bucket", started(Start::Locked), |name| {
            Req::put(name).query("versioning", "").body("<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>")
        }),
        case("get versioning", started(Start::Versioned), |name| Req::get(name).query("versioning", "")),
        case("put bucket tagging", started(Start::Bucket), |name| Req::put(name).query("tagging", "").body(TAGS)),
        case("get bucket tagging", stored(Start::Bucket, "tagging", TAGS, false), |name| Req::get(name).query("tagging", "")),
        case("delete bucket tagging", stored(Start::Bucket, "tagging", TAGS, false), |name| Req::delete(name).query("tagging", "")),
        case("put cors", started(Start::Bucket), |name| Req::put(name).query("cors", "").body(CORS).with_md5()),
        case("get cors", stored(Start::Bucket, "cors", CORS, true), |name| Req::get(name).query("cors", "")),
        case("delete cors", stored(Start::Bucket, "cors", CORS, true), |name| Req::delete(name).query("cors", "")),
        case("put lifecycle", started(Start::Bucket), |name| Req::put(name).query("lifecycle", "").body(LIFECYCLE).with_md5()),
        case("get lifecycle", stored(Start::Bucket, "lifecycle", LIFECYCLE, true), |name| Req::get(name).query("lifecycle", "")),
        case("delete lifecycle", stored(Start::Bucket, "lifecycle", LIFECYCLE, true), |name| Req::delete(name).query("lifecycle", "")),
        case("put encryption", started(Start::Bucket), |name| Req::put(name).query("encryption", "").body(ENCRYPTION)),
        case("get encryption", stored(Start::Bucket, "encryption", ENCRYPTION, false), |name| Req::get(name).query("encryption", "")),
        case("delete encryption", stored(Start::Bucket, "encryption", ENCRYPTION, false), |name| Req::delete(name).query("encryption", "")),
        case("put notification", started(Start::Bucket), |name| Req::put(name).query("notification", "").body(NOTIFICATION)),
        case("get notification", stored(Start::Bucket, "notification", NOTIFICATION, false), |name| Req::get(name).query("notification", "")),
        case("put object lock configuration", started(Start::Locked), |name| Req::put(name).query("object-lock", "").body(LOCK).with_md5()),
        case("get object lock configuration", started(Start::Locked), |name| Req::get(name).query("object-lock", "")),
        case("put policy", started(Start::Bucket), |name| Req::put(name).query("policy", "").body(POLICY.replace("BUCKET", name))),
        case("get policy", after(Start::Bucket, vec![Box::new(|name| Req::put(name).query("policy", "").body(POLICY.replace("BUCKET", name)))]), |name| Req::get(name).query("policy", "")),
        case("get policy status", after(Start::Bucket, vec![Box::new(|name| Req::put(name).query("policy", "").body(POLICY.replace("BUCKET", name)))]), |name| Req::get(name).query("policyStatus", "")),
        case("delete policy", after(Start::Bucket, vec![Box::new(|name| Req::put(name).query("policy", "").body(POLICY.replace("BUCKET", name)))]), |name| Req::delete(name).query("policy", "")),
        case("put replication", started(Start::Versioned), |name| Req::put(name).query("replication", "").body(REPLICATION)),
        case("put replication without versioning", started(Start::Bucket), |name| Req::put(name).query("replication", "").body(REPLICATION)),
        case("get replication", started(Start::Versioned), |name| Req::get(name).query("replication", "")),
        case("delete replication", started(Start::Versioned), |name| Req::delete(name).query("replication", "")),
    ];
    cases.extend(list_cases());
    cases
}

pub(super) fn list_cases() -> Vec<Case> {
    vec![
        case("list", started(Start::Versioned), |name| Req::get(name)),
        case("list with a prefix and a delimiter", started(Start::Versioned), |name| Req::get(name).query("prefix", "o").query("delimiter", "/").query("max-keys", "1")),
        case("list v2", started(Start::Versioned), |name| Req::get(name).query("list-type", "2").query("delimiter", "/").query("fetch-owner", "true")),
        case("list v2 from a token", started(Start::Versioned), |name| Req::get(name).query("list-type", "2").query("max-keys", "1").query("start-after", "obj").query("encoding-type", "url")),
        case("list versions", started(Start::Versioned), |name| Req::get(name).query("versions", "")),
        case("list versions from a marker", started(Start::Versioned), |name| Req::get(name).query("versions", "").query("key-marker", "obj").query("max-keys", "1")),
        case("list uploads", after(Start::Versioned, vec![Box::new(|name| Req::post(&format!("{name}/big")).query("uploads", ""))]), |name| Req::get(name).query("uploads", "")),
    ]
}

pub(super) fn object_cases() -> Vec<Case> {
    let versioned = || started(Start::Versioned);
    let locked = || started(Start::Locked);
    vec![
        case("put", started(Start::Bucket), |name| Req::put(&format!("{name}/new")).body("some data")),
        case("put over an object", versioned(), |name| Req::put(&format!("{name}/obj")).body("again")),
        case("put with metadata and tags", versioned(), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-meta-owner", "alice").header("x-amz-tagging", "a=b").header("content-type", "text/plain").body("some data")
        }),
        case("put under a lock", locked(), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-object-lock-mode", "GOVERNANCE").header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z").header("x-amz-object-lock-legal-hold", "ON").body("held")
        }),
        case("put with a customer key", versioned(), |name| {
            Req::put(&format!("{name}/new"))
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
                .body("secret")
        }),
        case("put with a managed key", versioned(), |name| Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption", "AES256").body("secret")),
        case("put with a kms key", versioned(), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption", "aws:kms").header("x-amz-server-side-encryption-aws-kms-key-id", "gateway-key").body("secret")
        }),
        case("put of a compressible object", versioned(), |name| Req::put(&format!("{name}/new.txt")).header("content-type", "text/plain").body("a".repeat(5000))),
        case("put with a condition", versioned(), |name| Req::put(&format!("{name}/obj")).header("if-none-match", "*").body("again")),
        case("get", versioned(), |name| Req::get(&format!("{name}/obj"))),
        case("get a version", versioned(), |name| Req::get(&format!("{name}/obj")).query("versionId", "null")),
        case("get a range", versioned(), |name| Req::get(&format!("{name}/obj")).header("range", "bytes=2-5")),
        case("get a part", versioned(), |name| Req::get(&format!("{name}/obj")).query("partNumber", "1")),
        case("get with overrides", versioned(), |name| Req::get(&format!("{name}/obj")).query("response-content-type", "text/csv").header("x-amz-checksum-mode", "ENABLED")),
        case("get with conditions", versioned(), |name| Req::get(&format!("{name}/obj")).header("if-none-match", "\"nope\"").header("if-modified-since", "Wed, 21 Oct 2015 07:28:00 GMT")),
        case("get with a wrong condition", versioned(), |name| Req::get(&format!("{name}/obj")).header("if-match", "\"nope\"")),
        case("head", versioned(), |name| Req::head(&format!("{name}/obj"))),
        case("head a version", versioned(), |name| Req::head(&format!("{name}/obj")).query("versionId", "null")),
        case("head a part", versioned(), |name| Req::head(&format!("{name}/obj")).query("partNumber", "1")),
        case("get an absent object", versioned(), |name| Req::get(&format!("{name}/absent"))),
        case("delete", versioned(), |name| Req::delete(&format!("{name}/obj"))),
        case("delete a version", versioned(), |name| Req::delete(&format!("{name}/obj")).query("versionId", "null")),
        case("delete under governance", locked(), |name| Req::delete(&format!("{name}/obj")).header("x-amz-bypass-governance-retention", "true")),
        case("delete with a condition", versioned(), |name| Req::delete(&format!("{name}/obj")).header("if-match", "*")),
        case("delete many", versioned(), |name| Req::post(name).query("delete", "").body(DELETE_MANY).with_md5()),
        case("delete many versions", versioned(), |name| Req::post(name).query("delete", "").body(DELETE_VERSIONS).with_md5()),
        case("delete many under a lock", locked(), |name| Req::post(name).query("delete", "").body(DELETE_MANY).with_md5()),
        case("delete many quietly", versioned(), |name| {
            Req::post(name).query("delete", "").body("<Delete><Quiet>true</Quiet><Object><Key>obj</Key></Object></Delete>").with_md5()
        }),
        case("put tagging", versioned(), |name| Req::put(&format!("{name}/obj")).query("tagging", "").body(TAGS)),
        case("get tagging", after(Start::Versioned, vec![Box::new(|name| Req::put(&format!("{name}/obj")).query("tagging", "").body(TAGS))]), |name| Req::get(&format!("{name}/obj")).query("tagging", "")),
        case("delete tagging", after(Start::Versioned, vec![Box::new(|name| Req::put(&format!("{name}/obj")).query("tagging", "").body(TAGS))]), |name| Req::delete(&format!("{name}/obj")).query("tagging", "")),
        case("get acl", versioned(), |name| Req::get(&format!("{name}/obj")).query("acl", "")),
        case("attributes", versioned(), |name| {
            Req::get(&format!("{name}/obj")).query("attributes", "").header("x-amz-object-attributes", "ETag,ObjectSize,StorageClass,Checksum,ObjectParts")
        }),
        case("put retention", locked(), |name| Req::put(&format!("{name}/obj")).query("retention", "").body(RETENTION).with_md5()),
        case("get retention", locked(), |name| Req::get(&format!("{name}/obj")).query("retention", "")),
        case("put legal hold", locked(), |name| Req::put(&format!("{name}/obj")).query("legal-hold", "").body(HOLD).with_md5()),
        case("get legal hold", locked(), |name| Req::get(&format!("{name}/obj")).query("legal-hold", "")),
        case("restore", versioned(), |name| Req::post(&format!("{name}/obj")).query("restore", "").body(RESTORE)),
        case("select", after(Start::Bucket, vec![Box::new(|name| Req::put(&format!("{name}/data.csv")).body("a,b\n1,2\n3,4\n"))]), |name| {
            Req::post(&format!("{name}/data.csv")).query("select", "").query("select-type", "2").body(SELECT)
        }),
    ]
}

pub(super) fn copy_cases() -> Vec<Case> {
    let versioned = || started(Start::Versioned);
    vec![
        case("copy", versioned(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj"))),
        case("copy a version", versioned(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj?versionId=null"))),
        case("copy with new metadata", versioned(), |name| {
            Req::put(&format!("{name}/copy"))
                .header("x-amz-copy-source", &format!("/{name}/obj"))
                .header("x-amz-metadata-directive", "REPLACE")
                .header("x-amz-tagging-directive", "REPLACE")
                .header("x-amz-tagging", "a=b")
                .header("x-amz-meta-new", "1")
                .header("x-amz-storage-class", "REDUCED_REDUNDANCY")
        }),
        case("copy onto itself", versioned(), |name| {
            Req::put(&format!("{name}/obj")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-metadata-directive", "REPLACE").header("x-amz-meta-new", "1")
        }),
        case("copy with conditions", versioned(), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-copy-source-if-match", "\"nope\"")
        }),
        case("copy with a source in other conditions", versioned(), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-copy-source-if-none-match", "\"nope\"").header("x-amz-copy-source-if-modified-since", "Wed, 21 Oct 2015 07:28:00 GMT")
        }),
        case("copy into encryption", versioned(), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-server-side-encryption", "AES256")
        }),
        case("copy into a customer key", versioned(), |name| {
            Req::put(&format!("{name}/copy"))
                .header("x-amz-copy-source", &format!("/{name}/obj"))
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
        }),
        case("copy from an encrypted source", after(Start::Versioned, vec![Box::new(|name| {
            Req::put(&format!("{name}/sealed"))
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
                .body("secret")
        })]), |name| {
            Req::put(&format!("{name}/copy"))
                .header("x-amz-copy-source", &format!("/{name}/sealed"))
                .header("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-copy-source-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-copy-source-server-side-encryption-customer-key-MD5", SSEC_MD5)
        }),
        case("rotate the key of an encrypted object", after(Start::Versioned, vec![Box::new(|name| {
            Req::put(&format!("{name}/sealed"))
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
                .body("secret")
        })]), |name| {
            Req::put(&format!("{name}/sealed"))
                .header("x-amz-copy-source", &format!("/{name}/sealed"))
                .header("x-amz-metadata-directive", "REPLACE")
                .header("x-amz-meta-new", "1")
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
                .header("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-copy-source-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-copy-source-server-side-encryption-customer-key-MD5", SSEC_MD5)
        }),
        case("copy of a compressed object", after(Start::Versioned, vec![Box::new(|name| Req::put(&format!("{name}/big.txt")).header("content-type", "text/plain").body("b".repeat(6000)))]), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/big.txt"))
        }),
        case("copy with a checksum", versioned(), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-checksum-algorithm", "SHA256")
        }),
        case("copy of an absent object", versioned(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/absent"))),
        case("copy under a lock", started(Start::Locked), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-object-lock-mode", "GOVERNANCE").header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z")
        }),
    ]
}

pub(super) fn multipart_cases() -> Vec<Case> {
    vec![
        case("create upload", started(Start::Versioned), |name| Req::post(&format!("{name}/big")).query("uploads", "")),
        case("create upload with options", started(Start::Versioned), |name| {
            Req::post(&format!("{name}/big")).query("uploads", "").header("x-amz-meta-a", "1").header("x-amz-tagging", "a=b").header("x-amz-server-side-encryption", "AES256")
        }),
        case("create upload with a customer key", started(Start::Locked), |name| {
            Req::post(&format!("{name}/big"))
                .query("uploads", "")
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
        }),
        case("upload a part", upload_seed(false), |name| Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).body("part data")),
        case("upload a part again", upload_seed(true), |name| Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).body("other part data")),
        case("copy a part", upload_seed(false), |name| {
            Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("x-amz-copy-source", &format!("/{name}/obj"))
        }),
        case("copy a range of an object as a part", upload_seed(false), |name| {
            Req::put(&format!("{name}/big")).query("partNumber", "2").query("uploadId", &upload_of(name)).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-copy-source-range", "bytes=1-4")
        }),
        case("list parts", upload_seed(true), |name| Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name))),
        case("list parts after a marker", upload_seed(true), |name| Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name)).query("part-number-marker", "0").query("max-parts", "1")),
        case("abort upload", upload_seed(true), |name| Req::delete(&format!("{name}/big")).query("uploadId", &upload_of(name))),
        case("complete upload", upload_seed(true), |name| Req::post(&format!("{name}/big")).query("uploadId", &upload_of(name)).body(complete_of(name))),
        case("list uploads of a prefix", upload_seed(true), |name| Req::get(name).query("uploads", "").query("prefix", "b").query("max-uploads", "1")),
    ]
}

#[test]
fn a_bucket_operation_survives_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        for cold in [false, true] {
            site.cold.set(cold);
            site.all_methods(bucket_cases(), &[0]).await;
        }
    });
}

#[test]
fn an_object_operation_survives_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(object_cases(), &[0, 1]).await;
        site.cold.set(true);
        site.all_methods(object_cases(), &[0]).await;
    });
}

#[test]
fn a_copy_survives_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(copy_cases(), &[0, 1]).await;
    });
}

#[test]
fn a_multipart_operation_survives_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(multipart_cases(), &[0, 1]).await;
        site.cold.set(true);
        site.all_methods(multipart_cases(), &[0]).await;
        let _ = StatusCode::OK;
    });
}

/// The requests of the surface on a server set up in another way (compression of objects, no key service, no TLS), every storage call failing in turn.
async fn on_a_server(setup: Setup) {
    let site = site_with(setup).await;
    site.all_calls(object_cases()).await;
    site.all_calls(copy_cases()).await;
    site.all_calls(multipart_cases()).await;
    site.all_calls(list_cases()).await;
}

#[test]
fn the_surface_survives_failing_calls_when_objects_are_compressed() {
    run(on_a_server(Setup { compression: true, ..Setup::full() }));
}

#[test]
fn the_surface_survives_failing_calls_without_a_key_service() {
    run(on_a_server(Setup { kms: false, ..Setup::full() }));
}

#[test]
fn the_surface_survives_failing_calls_over_plain_http() {
    run(on_a_server(Setup { tls: false, ..Setup::full() }));
}

#[test]
fn the_surface_survives_failing_calls_with_every_request_as_it_is() {
    run(on_a_server(Setup::full()));
}
