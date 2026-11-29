use super::*;
use crate::internal::s3select::csv::bufio_new_reader_size;
use std::io::Cursor;

#[test]
fn closing_a_reader_interrupts_a_splitter_waiting_for_room_in_the_queue() {
    let (close_tx, close_rx) = bounded(0);
    let (queue_tx, queue_rx) = bounded(0);
    let (input_tx, input_rx) = bounded(0);
    let buf = Arc::new(PMutex::new(bufio_new_reader_size(Box::new(Cursor::new(b"b,2\n")), 32)));
    let splitter = Splitter {
        buf,
        buffer_pool: Arc::new(bpool::Pool::default()),
        close_rx,
        queue_tx,
        input_tx,
    };

    drop(close_tx);
    splitter.run(b"a,1\n".to_vec(), None);
    assert!(queue_rx.recv().is_err());
    assert!(input_rx.recv().is_err());
}
