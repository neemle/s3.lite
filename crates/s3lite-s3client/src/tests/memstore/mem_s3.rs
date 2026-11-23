use crate::tests::fake::{Fake, Req, Resp};
use md5::Digest;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use crate::tests::memstore::state::State;
use crate::tests::memstore::stored::Stored;
use crate::tests::memstore::object_put::handle;

pub(crate) struct MemS3 {
    pub fake: Fake,
    pub state: Arc<Mutex<State>>,
}

impl MemS3 {
pub async fn start() -> MemS3 {
        let state = Arc::new(Mutex::new(State { page_size: 1000, ..Default::default() }));
        let st = state.clone();
        let fake = Fake::start(move |request| handle(&st, request)).await;
        MemS3 { fake, state }
    }

pub fn put(&self, bucket_key: &str, data: &[u8]) {
        self.state.lock().unwrap().objects.insert(bucket_key.to_string(), Stored { data: data.to_vec(), content_type: "application/octet-stream".into(), meta: vec![] });
    }

pub fn get(&self, bucket_key: &str) -> Option<Vec<u8>> {
        self.state.lock().unwrap().objects.get(bucket_key).map(|stored| stored.data.clone())
    }
}
