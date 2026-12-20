mod damage;
mod encode;
mod roundtrip;

use crate::{BucketRecord, Document};
use s3lite_time::Timestamp;

/// A record that holds a different value in every place.
fn full_record() -> BucketRecord {
    let mut record = BucketRecord::empty();
    record.name = "reports".to_owned();
    record.created = Timestamp::from_unix(1_700_000_000, 5).expect("a valid time");
    record.legacy_lock = true;
    for (index, document) in Document::ALL.into_iter().enumerate() {
        record.set_document(document, vec![index as u8 + 1; index + 1]);
        record.set_stamp(document, Timestamp::from_unix(1_700_000_100 + index as i64, index as u32).expect("a valid time"));
    }
    record
}
