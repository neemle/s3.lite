use crate::{Config, ERR_UNEXPECTED_EOF, SioError, decrypt_writer, encrypt};
use std::io::{Cursor, ErrorKind};
use tokio::io::{AsyncWrite, AsyncWriteExt};

#[tokio::test]
async fn retrying_shutdown_cannot_succeed_after_an_incomplete_final_package() {
    let config = Config {
        key: vec![6; 32],
        nonce: Some([3; 12]),
        ..Default::default()
    };
    let mut ciphertext = Vec::new();
    encrypt(&mut ciphertext, &mut Cursor::new(b"staged data"), config.clone()).unwrap();
    ciphertext.pop().unwrap();
    let mut writer: Box<dyn AsyncWrite + Send + Unpin> = decrypt_writer(tokio::io::sink(), config).unwrap();
    writer.write_all(&ciphertext).await.unwrap();

    for attempt in [1, 2] {
        let error = writer.shutdown().await.expect_err("incomplete ciphertext was accepted");
        assert_eq!(error.kind(), ErrorKind::UnexpectedEof, "attempt {attempt}");
        assert_eq!(
            error.get_ref().and_then(|cause| cause.downcast_ref::<SioError>()),
            Some(&ERR_UNEXPECTED_EOF),
            "attempt {attempt}",
        );
    }
}
