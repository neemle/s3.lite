//! The ranges a caller may ask of a file of the drive: what lies past the end of the file or past the largest offset
//! a file can have is refused with an answer, never with a panic and never with bytes of another range.
use super::*;

async fn drive_with_ten_bytes(tag: &str) -> (Arc<XlStorage>, UnitDir) {
    let (storage, dir) = open_drive(tag, FORMAT);
    storage.make_vol(&Ctx::background(), "photos").await.unwrap();
    std::fs::write(dir.child("photos/obj"), b"0123456789").unwrap();
    (storage, dir)
}

#[tokio::test]
async fn a_stream_of_a_range_whose_end_is_past_the_largest_offset_is_refused_as_a_range_the_file_cannot_satisfy() {
    let (storage, _dir) = drive_with_ten_bytes("range-overflow").await;
    let ctx = Ctx::background();

    for (offset, length) in [(i64::MAX, 1), (5, i64::MAX), (i64::MAX, i64::MAX)] {
        let error = storage.read_file_stream(&ctx, "photos", "obj", ByteRange { offset, length }).await.err().unwrap_or_else(|| panic!("the range {offset}+{length} was served"));
        assert!(is(&error, StorageError::FileCorrupt), "a range whose end cannot even be counted is a range the file does not hold, as one past its end is: {error:#}");
    }

    let mut tail = storage.read_file_stream(&ctx, "photos", "obj", ByteRange { offset: 6, length: 4 }).await.unwrap();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut tail, &mut bytes).unwrap();
    assert_eq!(bytes, b"6789", "a range that ends exactly at the end of the file is still served");
}
