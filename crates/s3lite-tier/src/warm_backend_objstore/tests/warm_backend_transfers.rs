use super::*;

#[test]
fn tier_client_options_disable_total_timeout_and_keep_the_30_second_connect_timeout() {
    let options = tier_client_options();
    assert_eq!(options.get_config_value(&ClientConfigKey::Timeout), None);
    assert_eq!(options.get_config_value(&ClientConfigKey::ConnectTimeout).as_deref(), Some("30s"));
}

/// What the faulty store refuses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Fails {
    Nothing,
    Put,
    Multipart,
    Part,
    Get,
    Delete,
    List,
}

#[derive(Debug)]
pub(super) struct FaultyStore {
    pub(super) inner: InMemory,
    fails: Mutex<Fails>,
}

impl std::fmt::Display for FaultyStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "faulty({})", self.inner)
    }
}

/// An upload whose every part is refused.
#[derive(Debug)]
struct RefusedParts;

#[async_trait]
impl MultipartUpload for RefusedParts {
    fn put_part(&mut self, _data: PutPayload) -> object_store::UploadPart {
        Box::pin(async { Err(refusal()) })
    }

    async fn complete(&mut self) -> object_store::Result<PutResult> {
        Err(refusal())
    }

    async fn abort(&mut self) -> object_store::Result<()> {
        Ok(())
    }
}

pub(super) fn refusal() -> object_store::Error {
    object_store::Error::Generic { store: "faulty", source: "the store refuses".into() }
}

impl FaultyStore {
    fn refuses(&self, operation: Fails) -> object_store::Result<()> {
        if *self.fails.lock().unwrap() == operation { Err(refusal()) } else { Ok(()) }
    }
}

#[async_trait]
impl ObjectStore for FaultyStore {
    async fn put_opts(&self, location: &StorePath, payload: PutPayload, options: PutOptions) -> object_store::Result<PutResult> {
        self.refuses(Fails::Put)?;
        self.inner.put_opts(location, payload, options).await
    }

    async fn put_multipart_opts(&self, location: &StorePath, options: MultipartOptions) -> object_store::Result<Box<dyn MultipartUpload>> {
        self.refuses(Fails::Multipart)?;
        if *self.fails.lock().unwrap() == Fails::Part {
            return Ok(Box::new(RefusedParts));
        }
        self.inner.put_multipart_opts(location, options).await
    }

    async fn get_opts(&self, location: &StorePath, options: GetOptions) -> object_store::Result<object_store::GetResult> {
        self.refuses(Fails::Get)?;
        self.inner.get_opts(location, options).await
    }

    fn delete_stream(&self, locations: BoxStream<'static, object_store::Result<StorePath>>) -> BoxStream<'static, object_store::Result<StorePath>> {
        match self.refuses(Fails::Delete) {
            Ok(()) => self.inner.delete_stream(locations),
            Err(error) => futures::stream::once(async move { Err(error) }).boxed(),
        }
    }

    fn list(&self, prefix: Option<&StorePath>) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        match self.refuses(Fails::List) {
            Ok(()) => self.inner.list(prefix),
            Err(error) => futures::stream::once(async move { Err(error) }).boxed(),
        }
    }

    async fn list_with_delimiter(&self, prefix: Option<&StorePath>) -> object_store::Result<ListResult> {
        self.inner.list_with_delimiter(prefix).await
    }

    async fn copy_opts(&self, from: &StorePath, to: &StorePath, options: CopyOptions) -> object_store::Result<()> {
        self.inner.copy_opts(from, to, options).await
    }
}

pub(super) fn faulty(prefix: &str) -> (CloudTier, Arc<FaultyStore>) {
    let store = Arc::new(FaultyStore { inner: InMemory::new(), fails: Mutex::new(Fails::Nothing) });
    let tier = CloudTier { store: store.clone(), bucket: "bkt".to_string(), prefix: prefix.to_string(), storage_class: String::new() };
    (tier, store)
}

pub(super) fn failing(store: &FaultyStore, operation: Fails) {
    *store.fails.lock().unwrap() = operation;
}

pub(super) fn data(size: usize) -> Vec<u8> {
    (0..size).map(|index| (index * 7 % 251) as u8).collect()
}

pub(super) fn reader(bytes: &[u8]) -> Box<dyn AsyncRead + Unpin + Send> {
    Box::new(std::io::Cursor::new(bytes.to_vec()))
}

async fn read_all(mut source: Box<dyn AsyncRead + Unpin + Send>) -> Vec<u8> {
    let mut bytes = Vec::new();
    source.read_to_end(&mut bytes).await.unwrap();
    bytes
}

#[tokio::test]
async fn a_small_object_goes_below_the_prefix_and_comes_back() {
    let (tier, store) = faulty("tier1");
    let body = data(1000);
    tier.put("a/b", reader(&body), 1000, HashMap::new()).await.unwrap();
    assert_eq!(store.inner.get(&StorePath::from("tier1/a/b")).await.unwrap().bytes().await.unwrap().to_vec(), body);
    assert_eq!(read_all(tier.get("a/b", 0, 0).await.unwrap()).await, body);
}

#[tokio::test]
async fn the_length_limits_what_is_uploaded() {
    let (tier, _) = faulty("");
    tier.put("object", reader(&data(100)), 40, HashMap::new()).await.unwrap();
    assert_eq!(read_all(tier.get("object", 0, 0).await.unwrap()).await, data(100)[..40].to_vec());
}

#[tokio::test]
async fn a_large_object_goes_up_in_parts() {
    let (tier, _) = faulty("");
    let body = data((17 << 20) + 5);
    tier.put("big", reader(&body), body.len() as i64, HashMap::new()).await.unwrap();
    assert_eq!(read_all(tier.get("big", 0, 0).await.unwrap()).await, body);
}

#[tokio::test]
async fn the_metadata_and_the_storage_class_are_stored_with_the_object() {
    let (mut tier, store) = faulty("");
    tier.storage_class = "Cool".to_string();
    tier.put("object", reader(b"abc"), 3, HashMap::from([("origin".to_string(), "bucket/key".to_string())])).await.unwrap();
    let stored = store.inner.get(&StorePath::from("object")).await.unwrap();
    assert_eq!(stored.attributes.get(&Attribute::Metadata("origin".into())).map(|value| value.to_string()), Some("bucket/key".to_string()));
    assert_eq!(stored.attributes.get(&Attribute::StorageClass).map(|value| value.to_string()), Some("Cool".to_string()));
}

#[tokio::test]
async fn reads_are_bounded_open_ended_or_whole() {
    let (tier, _) = faulty("");
    let body = data(500);
    tier.put("object", reader(&body), 500, HashMap::new()).await.unwrap();
    assert_eq!(read_all(tier.get("object", 10, 20).await.unwrap()).await, body[10..30].to_vec());
    assert_eq!(read_all(tier.get("object", 0, 20).await.unwrap()).await, body[..20].to_vec());
    assert_eq!(read_all(tier.get("object", 450, 0).await.unwrap()).await, body[450..].to_vec());
    assert_eq!(read_all(tier.get("object", 0, 0).await.unwrap()).await, body);
}

#[tokio::test]
async fn removing_an_object_and_the_in_use_probe() {
    let (tier, _) = faulty("p");
    assert!(!tier.in_use().await.unwrap());
    tier.put("x", reader(&[1, 2, 3]), 3, HashMap::new()).await.unwrap();
    assert!(tier.in_use().await.unwrap());
    tier.remove("x").await.unwrap();
    assert!(!tier.in_use().await.unwrap());
    let (without_prefix, _) = faulty("");
    without_prefix.put("x", reader(&[1]), 1, HashMap::new()).await.unwrap();
    assert!(without_prefix.in_use().await.unwrap(), "a tier without prefix owns the whole bucket");
}

#[tokio::test]
async fn a_missing_object_is_an_object_not_found() {
    let (tier, _) = faulty("");
    let error = tier.get("nope", 0, 0).await.err().expect("missing");
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&error).is_some(), "{error:#}");
}

#[tokio::test]
async fn a_store_that_refuses_fails_every_call_with_its_error() {
    for (operation, label) in [(Fails::Put, "put"), (Fails::Multipart, "multipart"), (Fails::Get, "get"), (Fails::Delete, "remove"), (Fails::List, "in use")] {
        let (tier, store) = faulty("");
        tier.put("seed", reader(b"x"), 1, HashMap::new()).await.unwrap();
        failing(&store, operation);
        let error = match label {
            "put" => tier.put("object", reader(b"x"), 1, HashMap::new()).await.map(|_| ()).unwrap_err(),
            "multipart" => tier.put("object", reader(&data(CHUNK)), CHUNK as i64, HashMap::new()).await.map(|_| ()).unwrap_err(),
            "get" => tier.get("seed", 0, 0).await.map(|_| ()).unwrap_err(),
            "remove" => tier.remove("seed").await.unwrap_err(),
            _ => tier.in_use().await.map(|_| ()).unwrap_err(),
        };
        assert!(error.to_string().contains("the store refuses"), "{label}: {error:#}");
    }
}

/// A source that gives `first` bytes and then fails.
pub(super) struct Failing {
    pub(super) first: Vec<u8>,
}

impl AsyncRead for Failing {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        if self.first.is_empty() {
            return std::task::Poll::Ready(Err(std::io::Error::other("the source broke")));
        }
        let count = self.first.len().min(buffer.remaining());
        let part: Vec<u8> = self.first.drain(..count).collect();
        buffer.put_slice(&part);
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn a_source_that_breaks_during_a_multipart_upload_leaves_no_object() {
    let (tier, store) = faulty("");
    let source = Box::new(Failing { first: data(CHUNK) });
    let error = tier.put("object", source, (CHUNK * 2) as i64, HashMap::new()).await.unwrap_err();
    assert!(error.to_string().contains("the source broke"), "{error:#}");
    assert!(store.inner.get(&StorePath::from("object")).await.is_err(), "the upload was aborted");
}
