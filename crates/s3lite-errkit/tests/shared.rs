use s3lite_errkit::{dup_io, find, has, has_io_kind, Shared};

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

#[test]
fn a_shared_error_is_transparent_for_the_source_chain() {
    let inner = anyhow::Error::new(Chunk::Malformed);
    let shared = Shared::new(inner);
    assert!(std::error::Error::source(&shared).is_none());
    assert_eq!(shared.to_string(), "malformed chunked encoding");
    assert!(shared.is::<Chunk>());
}

#[test]
fn dup_io_keeps_kind_os_code_and_the_shared_payload() {
    let os = std::io::Error::from_raw_os_error(2);
    assert_eq!(dup_io(&os).raw_os_error(), Some(2));
    let plain = std::io::Error::new(std::io::ErrorKind::TimedOut, "slow");
    let copy = dup_io(&plain);
    assert_eq!((copy.kind(), copy.to_string()), (std::io::ErrorKind::TimedOut, "slow".to_string()));
    let typed = Shared::into_io(anyhow::Error::new(Chunk::Malformed));
    assert!(has(&dup_io(&typed), &Chunk::Malformed));
}
