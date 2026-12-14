//! The listing cache id a marker carries is one plain path segment.

use super::*;
use crate::{DeleteAllSupport, MetacacheHost};
use s3lite_ctx::Ctx;
use std::sync::Mutex;

#[derive(Default)]
struct DeletedPaths(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl MetacacheHost for DeletedPaths {
    fn delete_all_support(&self) -> DeleteAllSupport {
        DeleteAllSupport::Supported
    }

    async fn delete_all(&self, _context: &Ctx, _volume: &str, prefix: &str) {
        self.0.lock().unwrap().push(prefix.into());
    }
}

const NAMES: [&str; 8] = ["", ".", "..", "../..", "../sibling", "nested/name", "nested\\name", "nul\0name"];

#[test]
fn a_marker_cache_id_names_one_plain_segment() {
    for name in NAMES {
        let marker = format!("annual/report.pdf[s3lite_cache:v2,return:,id:{name}]");
        let mut listing = ListPathOptions { bucket: "archives".into(), marker, ..Default::default() };
        listing.parse_marker();
        assert_eq!(listing.marker, "annual/report.pdf");
        assert!(listing.create, "{name:?}");
        assert!(uuid::Uuid::parse_str(&listing.id).is_ok(), "{name:?} became the cache id {:?}", listing.id);
    }
}

#[tokio::test]
async fn a_cache_deletes_nothing_outside_its_own_folder() {
    let context = Ctx::background();
    let host = DeletedPaths::default();
    for name in NAMES {
        Metacache { bucket: "archives".into(), id: name.into(), ..Default::default() }.delete(&context, &host).await;
    }
    assert_eq!(*host.0.lock().unwrap(), Vec::<String>::new());
}
