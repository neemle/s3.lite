//! A JSON lines reader that is closed while the splitter still has input: the splitter stops where it is blocked and the reader ends.
use super::new_p_reader;
use crate::internal::ioutil::IoCloser;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// An input that never ends: the same record over and over.
struct Endless {
    closed: Arc<AtomicBool>,
}

impl Read for Endless {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        const RECORD: &[u8] = b"{\"a\":1}\n";
        for (at, byte) in buffer.iter_mut().enumerate() {
            *byte = RECORD[at % RECORD.len()];
        }
        Ok(buffer.len())
    }
}

impl IoCloser for Endless {
    fn close(&mut self) -> anyhow::Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn closing_a_reader_whose_splitter_waits_for_room_in_the_queue_ends_the_splitter_and_closes_the_input() {
    let closed = Arc::new(AtomicBool::new(false));
    let mut reader = new_p_reader(Box::new(Endless { closed: closed.clone() }));
    // the first record starts the splitter; nobody reads the rest, so the splitter ends up waiting for room in the queue
    reader.read_into().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    reader.close().unwrap();
    assert!(closed.load(Ordering::SeqCst));
    // the rest of what was split is still read, then the reader reports the end of its input
    let mut error = None;
    for _ in 0..1_000_000 {
        match reader.read_into() {
            Ok(_) => {}
            Err(failed) => {
                error = Some(failed);
                break;
            }
        }
    }
    assert!(s3lite_errkit::is_stream_end(&error.expect("the reader ends")));
}
