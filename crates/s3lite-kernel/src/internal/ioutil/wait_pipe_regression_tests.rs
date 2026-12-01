use super::io_pipe;
use std::io::ErrorKind;
use std::time::Duration;

#[test]
fn a_second_writer_sees_reader_close_before_the_first_writer_has_cleared_its_bytes() {
    let (reader, writer) = io_pipe();

    // The first writer published its bytes and is still parked in its condition wait.
    {
        let mut pipe = writer.pipe.0.lock();
        pipe.data = b"first chunk".to_vec();
        pipe.has_data = true;
    }
    reader.close_with_error(Some(anyhow::anyhow!("archive closed"))).unwrap();

    std::thread::scope(|scope| {
        let (result, received) = std::sync::mpsc::channel();
        let writer = &writer;
        let second = scope.spawn(move || result.send(writer.write_from(b"next chunk")).unwrap());
        let outcome = received.recv_timeout(Duration::from_secs(2));
        // Release old implementations that incorrectly wait for the first writer.
        writer.close().unwrap();
        second.join().unwrap();
        let error = outcome.expect("a closed reader must release the writer").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BrokenPipe);
        assert_eq!(error.to_string(), "archive closed");
    });
}
