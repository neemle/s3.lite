use super::new_seeded;
use std::io::Read;

#[tokio::test]
async fn a_short_read_preserves_the_rest_of_the_seeded_stream() {
    let mut whole = [0; 20];
    new_seeded(42).read_exact(&mut whole).unwrap();

    let mut reader = new_seeded(42);
    let mut partitioned = [0; 20];
    reader.read_exact(&mut partitioned[..3]).unwrap();
    tokio::io::AsyncReadExt::read_exact(&mut reader, &mut partitioned[3..5]).await.unwrap();
    reader.read_exact(&mut partitioned[5..]).unwrap();

    assert_eq!(partitioned, whole);
}
