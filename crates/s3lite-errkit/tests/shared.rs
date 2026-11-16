use s3lite_errkit::{find, has, has_io_kind, Shared};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum Chunk {
    #[error("malformed chunked encoding")]
    Malformed,
}

#[test]
fn copies_print_like_the_original_and_stay_matchable() {
    let shared = Shared::new(anyhow::Error::new(Chunk::Malformed).context("reading the body"));
    for copy in [shared.error(), shared.error()] {
        assert_eq!(copy.to_string(), "reading the body");
        assert!(has(&copy, &Chunk::Malformed));
        assert_eq!(find::<_, Chunk>(&copy), Some(&Chunk::Malformed));
    }
}

#[test]
fn an_io_error_carries_the_typed_error_and_keeps_the_kind() {
    let io = Shared::into_io(anyhow::Error::new(Chunk::Malformed));
    assert_eq!(io.kind(), std::io::ErrorKind::Other);
    assert!(has(&io, &Chunk::Malformed));
    assert_eq!(io.to_string(), "malformed chunked encoding");
    let nested = Shared::into_io(anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::NotFound)));
    assert_eq!(nested.kind(), std::io::ErrorKind::NotFound);
    assert!(has_io_kind(&anyhow::Error::from(nested), std::io::ErrorKind::NotFound));
}
