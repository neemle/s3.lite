use super::*;

const METHODS: [&str; 31] = [
    "lock_objects", "prepare_copy_object", "make_bucket", "get_bucket_info", "list_buckets", "delete_bucket", "list_objects", "list_objects_v2",
    "list_object_versions", "walk", "get_object_n_info", "get_object_info", "put_object", "copy_object", "delete_object", "delete_objects",
    "transition_object", "restore_transitioned_object", "restore_request", "list_multipart_uploads", "new_multipart_upload", "copy_object_part",
    "put_object_part", "get_multipart_info", "list_object_parts", "abort_multipart_upload", "complete_multipart_upload", "put_object_metadata",
    "put_object_tags", "get_object_tags", "delete_object_tags",
];

pub(crate) const SSEC_KEY: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";
pub(crate) const SSEC_MD5: &str = "hRasmdxgYDKV3nvbahU1MA==";
pub(crate) const DELETE_MANY: &str = "<Delete><Object><Key>obj</Key></Object><Object><Key>other</Key></Object><Object><Key>absent</Key></Object></Delete>";
pub(crate) const DELETE_VERSIONS: &str = "<Delete><Object><Key>obj</Key><VersionId>null</VersionId></Object><Object><Key>other</Key></Object></Delete>";
pub(crate) const RESTORE: &str = "<RestoreRequest><Days>1</Days></RestoreRequest>";
const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::BUCKET/*"]}]}"#;
pub(crate) const SELECT: &str = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const REPLICATION: &str = "<ReplicationConfiguration><Role>arn:aws:iam::123456789012:role/x</Role><Rule><ID>r</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:aws:s3:::remote</Bucket></Destination></Rule></ReplicationConfiguration>";

pub(crate) type Seed = Box<dyn Fn(&'static Gateway, String) -> BoxFuture<'static, ()> + Send + Sync>;
pub(crate) type Build = Box<dyn Fn(&str) -> Req + Send + Sync>;

pub(crate) struct Case {
    pub(crate) what: &'static str,
    pub(crate) seed: Seed,
    pub(crate) build: Build,
}

pub(crate) fn case(what: &'static str, seed: Seed, build: impl Fn(&str) -> Req + Send + Sync + 'static) -> Case {
    Case { what, seed, build: Box::new(build) }
}

pub(crate) fn started(start: Start) -> Seed {
    Box::new(move |gateway, name| Box::pin(async move { prepare(gateway, &name, start).await }))
}

/// The bucket of `start`, then the requests `steps` builds, which must all succeed.
pub(crate) fn after(start: Start, steps: Vec<Build>) -> Seed {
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

pub(crate) fn upload_seed(with_part: bool) -> Seed {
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

pub(crate) fn upload_of(name: &str) -> String {
    UPLOADS.lock().get(name).cloned().unwrap_or_default()
}

pub(crate) fn complete_of(name: &str) -> String {
    let etag = PARTS.lock().get(name).cloned().unwrap_or_default();
    format!("<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{etag}</ETag></Part></CompleteMultipartUpload>")
}

impl Site {
    /// The request of the case once for each method failing at its `pass`-th call (0: from the first one on).
    pub(crate) async fn each_method(&self, case: &Case, passes: &[usize]) {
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
    pub(crate) async fn each_call(&self, case: &Case) {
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

    pub(crate) async fn all_calls(&self, cases: Vec<Case>) {
        for case in &cases {
            self.each_call(case).await;
        }
    }

    pub(crate) async fn all_methods(&self, cases: Vec<Case>, passes: &[usize]) {
        for case in &cases {
            self.each_method(case, passes).await;
        }
    }
}

pub(crate) fn bucket_cases() -> Vec<Case> {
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

pub(crate) fn list_cases() -> Vec<Case> {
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
