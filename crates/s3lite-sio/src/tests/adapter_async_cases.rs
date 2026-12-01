use super::*;
use std::collections::VecDeque;
use std::io::{self, Cursor, ErrorKind, Read};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};

type AsyncReader = Box<dyn AsyncRead + Send + Unpin>;
type AsyncWriter = Box<dyn AsyncWrite + Send + Unpin>;

struct AsyncSource {
    input: Cursor<Vec<u8>>,
    pause: bool,
    fail: bool,
}

impl AsyncRead for AsyncSource {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, dst: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        if std::mem::take(&mut self.pause) {
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        if std::mem::take(&mut self.fail) {
            return Poll::Ready(Err(io::Error::new(ErrorKind::TimedOut, "source read timed out")));
        }
        let mut chunk = [0; 7];
        let capacity = dst.remaining().min(chunk.len());
        let n = Read::read(&mut self.input, &mut chunk[..capacity])?;
        dst.put_slice(&chunk[..n]);
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn the_async_decoder_waits_for_input_and_preserves_a_read_timeout() {
    let ciphertext = seal_dare(b"stream piece", dare_config());
    let source = AsyncSource {
        input: Cursor::new(ciphertext),
        pause: true,
        fail: true,
    };
    let mut reader: AsyncReader = decrypt_reader(source, dare_config()).unwrap();
    let mut plain = Vec::new();
    let error = reader.read_to_end(&mut plain).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    assert_eq!(error.to_string(), "source read timed out");
    assert!(plain.is_empty());
    reader.read_to_end(&mut plain).await.unwrap();
    assert_eq!(plain, b"stream piece");
}

#[tokio::test]
async fn the_async_decoder_reports_eof_inside_a_package_without_output() {
    let mut ciphertext = seal_dare(b"stream piece", dare_config());
    ciphertext.pop();
    let source = AsyncSource {
        input: Cursor::new(ciphertext),
        pause: false,
        fail: false,
    };
    let mut reader: AsyncReader = decrypt_reader(source, dare_config()).unwrap();
    let mut plain = Vec::new();
    let error = reader.read_to_end(&mut plain).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
    assert_eq!(
        error.get_ref().unwrap().downcast_ref::<SioError>(),
        Some(&ERR_UNEXPECTED_EOF)
    );
    assert!(plain.is_empty());
}

enum SinkStep {
    Pause,
    Fail,
    NoProgress,
}

#[derive(Default)]
struct SinkState {
    output: Vec<u8>,
    flushes: usize,
    shutdowns: usize,
}

struct AsyncSink {
    steps: VecDeque<SinkStep>,
    state: Arc<Mutex<SinkState>>,
}

impl AsyncWrite for AsyncSink {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, input: &[u8]) -> Poll<io::Result<usize>> {
        match self.steps.pop_front() {
            Some(SinkStep::Pause) => {
                cx.waker().wake_by_ref();
                Poll::Pending
            }
            Some(SinkStep::Fail) => Poll::Ready(Err(io::Error::new(ErrorKind::BrokenPipe, "sink write failed"))),
            Some(SinkStep::NoProgress) => Poll::Ready(Ok(0)),
            None => {
                let n = input.len().min(3);
                self.state.lock().unwrap().output.extend_from_slice(&input[..n]);
                Poll::Ready(Ok(n))
            }
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.state.lock().unwrap().flushes += 1;
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.state.lock().unwrap().shutdowns += 1;
        Poll::Ready(Ok(()))
    }
}

fn sink(steps: impl Into<VecDeque<SinkStep>>) -> (AsyncSink, Arc<Mutex<SinkState>>) {
    let state = Arc::new(Mutex::new(SinkState::default()));
    (
        AsyncSink {
            steps: steps.into(),
            state: state.clone(),
        },
        state,
    )
}

fn ready<T>(poll: Poll<io::Result<T>>) -> io::Result<T> {
    match poll {
        Poll::Pending => panic!("operation unexpectedly pending"),
        Poll::Ready(result) => result,
    }
}

#[test]
fn the_writer_drains_pending_plaintext_before_accepting_more_ciphertext() {
    let (sink, state) = sink([SinkStep::Pause, SinkStep::Fail, SinkStep::NoProgress]);
    let mut writer: AsyncWriter = decrypt_writer(sink, dare_config()).unwrap();
    let ciphertext = seal_dare(b"output piece", dare_config());
    let mut context = Context::from_waker(Waker::noop());
    let mut writer = Pin::new(&mut writer);
    assert_eq!(
        ready(writer.as_mut().poll_write(&mut context, &ciphertext)).unwrap(),
        ciphertext.len()
    );
    assert!(writer.as_mut().poll_write(&mut context, b"").is_pending());
    let error = ready(writer.as_mut().poll_write(&mut context, b"")).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    let error = ready(writer.as_mut().poll_flush(&mut context)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::WriteZero);
    ready(writer.as_mut().poll_flush(&mut context)).unwrap();
    ready(writer.as_mut().poll_shutdown(&mut context)).unwrap();
    let error = ready(writer.as_mut().poll_write(&mut context, b"later data")).unwrap_err();
    assert!(error.to_string().contains("closed writer"));
    let state = state.lock().unwrap();
    assert_eq!(state.output, b"output piece");
    assert_eq!((state.flushes, state.shutdowns), (1, 1));
}

#[test]
fn shutdown_waits_for_the_output_sink_after_authentication() {
    let (sink, state) = sink([SinkStep::Pause]);
    let mut writer: AsyncWriter = decrypt_writer(sink, dare_config()).unwrap();
    let ciphertext = seal_dare(b"last piece", dare_config());
    let mut context = Context::from_waker(Waker::noop());
    let mut writer = Pin::new(&mut writer);
    ready(writer.as_mut().poll_write(&mut context, &ciphertext)).unwrap();
    assert!(writer.as_mut().poll_shutdown(&mut context).is_pending());
    assert_eq!(state.lock().unwrap().shutdowns, 0);
    ready(writer.as_mut().poll_shutdown(&mut context)).unwrap();
    let state = state.lock().unwrap();
    assert_eq!(state.output, b"last piece");
    assert_eq!(state.shutdowns, 1);
}

#[test]
fn the_writer_refuses_an_invalid_key_and_forwards_authentication_errors() {
    let (destination, _) = sink([]);
    let result: anyhow::Result<AsyncWriter> = decrypt_writer(destination, Config::default());
    assert_eq!(
        result.err().unwrap().downcast_ref::<SioError>(),
        Some(&ERR_INVALID_KEY_SIZE)
    );

    let (destination, state) = sink([]);
    let wrong_key = Config {
        key: vec![8; 32],
        ..dare_config()
    };
    let mut writer: AsyncWriter = decrypt_writer(destination, wrong_key).unwrap();
    let ciphertext = seal_dare(b"secret data", dare_config());
    let mut context = Context::from_waker(Waker::noop());
    let error = ready(Pin::new(&mut writer).poll_write(&mut context, &ciphertext)).unwrap_err();
    assert_eq!(
        error.get_ref().unwrap().downcast_ref::<SioError>(),
        Some(&NOT_AUTHENTIC)
    );
    let error = ready(Pin::new(&mut writer).poll_shutdown(&mut context)).unwrap_err();
    assert_eq!(
        error.get_ref().unwrap().downcast_ref::<SioError>(),
        Some(&NOT_AUTHENTIC)
    );
    let state = state.lock().unwrap();
    assert!(state.output.is_empty());
    assert_eq!(state.shutdowns, 0);
}

#[test]
fn shutdown_after_a_short_package_does_not_close_the_output_sink() {
    let (destination, state) = sink([]);
    let mut writer: AsyncWriter = decrypt_writer(destination, dare_config()).unwrap();
    let mut ciphertext = seal_dare(b"last package", dare_config());
    ciphertext.truncate(9);
    let mut context = Context::from_waker(Waker::noop());
    let mut writer = Pin::new(&mut writer);
    ready(writer.as_mut().poll_write(&mut context, &ciphertext)).unwrap();
    let error = ready(writer.as_mut().poll_shutdown(&mut context)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
    let state = state.lock().unwrap();
    assert!(state.output.is_empty());
    assert_eq!(state.shutdowns, 0);
}
