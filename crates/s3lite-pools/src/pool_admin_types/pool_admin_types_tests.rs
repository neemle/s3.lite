//! The small helpers of the rebalance administration: the reader a rebalance streams a source object through, and the
//! order the versions of an object are moved in.
use super::{RebalanceError, RebalanceSrcReader, VersionsSorter};
use crate::*;
use s3lite_time::Timestamp;

fn source(body: &[u8]) -> GetObjectReader {
    GetObjectReader {
        reader: Box::new(std::io::Cursor::new(body.to_vec())),
        obj_info: ObjectInfo::default(),
        clean_up_fns: Vec::new(),
        once: std::sync::Once::new(),
    }
}

#[test]
fn the_reader_of_a_rebalance_source_stops_at_the_limit_it_was_given() {
    let mut object = source(b"the bytes");
    let mut limited = RebalanceSrcReader::new(&mut object, 4);
    let mut buffer = [0u8; 8];

    assert_eq!(std::io::Read::read(&mut limited, &mut buffer).unwrap(), 4, "a read never crosses the limit");
    assert_eq!(&buffer[..4], b"the ");
    assert_eq!(std::io::Read::read(&mut limited, &mut buffer).unwrap(), 0, "the limit is spent, so the reader is at its end");
}

#[test]
fn a_rebalance_source_without_a_limit_is_read_to_the_end_of_the_object() {
    let mut object = source(b"the bytes");
    let mut all = RebalanceSrcReader::new(&mut object, -1);
    let mut buffer = [0u8; 8];

    assert_eq!(std::io::Read::read(&mut all, &mut buffer).unwrap(), 8, "the whole buffer is offered to the object");
    assert_eq!(std::io::Read::read(&mut all, &mut buffer).unwrap(), 1, "the last byte of the object is still read");
    assert_eq!(std::io::Read::read(&mut all, &mut buffer).unwrap(), 0, "and then it is over");
}

#[test]
fn a_limit_wider_than_the_object_is_answered_by_the_object() {
    let mut object = source(b"the bytes");
    let mut limited = RebalanceSrcReader::new(&mut object, 100);
    let mut buffer = [0u8; 8];

    assert_eq!(std::io::Read::read(&mut limited, &mut buffer).unwrap(), 8);
    assert_eq!(std::io::Read::read(&mut limited, &mut buffer).unwrap(), 1);
    assert_eq!(std::io::Read::read(&mut limited, &mut buffer).unwrap(), 0, "the object ended before the limit did");
}

#[test]
fn the_versions_of_an_object_are_ordered_from_the_oldest_write_to_the_newest() {
    let at = |seconds: i64| Timestamp::from_secs_nanos(seconds, 0);
    let mut versions = vec![
        FileInfo { name: "a.txt".to_string(), mod_time: at(1_700_000_002), ..Default::default() },
        FileInfo { name: "a.txt".to_string(), mod_time: at(1_700_000_000), ..Default::default() },
        FileInfo { name: "a.txt".to_string(), mod_time: at(1_700_000_001), ..Default::default() },
    ];

    VersionsSorter(&mut versions).reverse();

    assert_eq!(versions.iter().map(|version| version.mod_time).collect::<Vec<_>>(), vec![at(1_700_000_000), at(1_700_000_001), at(1_700_000_002)]);
}

#[test]
fn a_rebalance_that_names_the_same_pool_twice_is_refused() {
    assert_eq!(RebalanceError::SrcDstPoolSame.to_string(), "source and destination pool are the same");
}

/// The report one finished step of a rebalance makes, as the watchers of the rebalance trace read it.
#[tokio::test]
async fn a_finished_rebalance_step_is_reported_to_the_watchers_of_the_rebalance_trace() {
    let deps = ObjectLayerDeps::standalone();
    let (sender, mut received) = tokio::sync::mpsc::channel(8);
    let stop = tokio_util::sync::CancellationToken::new();
    deps.tele.trace.subscribe(crate::admin_types::TRACE_REBALANCE, sender, stop.clone(), None).expect("a watcher of the rebalance trace");

    let failure = anyhow::anyhow!("the drive of the pool refused the move");
    let step = RebalanceMetrics::default().log(&deps, RebalanceMetric(1), 2, &["photos".to_string(), "archive/image.jpg".to_string()]);
    step(4_096, Some(&failure));

    let reported = received.recv().await.expect("the watcher of the rebalance trace got the step");
    assert_eq!(reported.trace_type, crate::admin_types::TRACE_REBALANCE, "a rebalance step is published on the rebalance trace");
    assert_eq!(reported.func_name, "rebalance.RebalanceBucket (pool-id=2)", "the step names the metric that finished and the pool it ran on");
    assert_eq!(reported.path, "photos archive/image.jpg", "the paths the step was started with are carried as one name");
    assert_eq!(reported.bytes, 4_096, "the size the caller reports is the size of the step");
    assert_eq!(reported.error, "the drive of the pool refused the move", "a step that failed carries the error it was given");
    assert_eq!(reported.node_name, deps.host.node.local_node_name(), "the step names the node that ran it");
    stop.cancel();
}

/// A node whose watchers read another trace gets no rebalance step: the report is published only for the trace it belongs to.
#[tokio::test]
async fn a_rebalance_step_is_not_reported_to_the_watchers_of_another_trace() {
    let deps = ObjectLayerDeps::standalone();
    let (sender, mut received) = tokio::sync::mpsc::channel(8);
    let stop = tokio_util::sync::CancellationToken::new();
    deps.tele.trace.subscribe(crate::admin_types::TRACE_STORAGE, sender, stop.clone(), None).expect("a watcher of the storage trace");
    assert_eq!(deps.tele.trace.num_subscribers(crate::admin_types::TRACE_REBALANCE), 0, "nobody watches the rebalance trace of this node");

    RebalanceMetrics::default().log(&deps, RebalanceMetric(4), 0, &[])(0, None);

    assert!(received.try_recv().is_err(), "the step of a rebalance is not published to the watcher of another trace");
    stop.cancel();
}

/// A source stream that answers no byte: what the drive holding the source of a rebalance answers when it lost it.
struct BrokenSource;

impl tokio::io::AsyncRead for BrokenSource {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, _buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the drive holding the source stopped answering")))
    }
}

/// A rebalance that copies a name its source drive cannot answer for must see the failure, not a short read of zeroes.
#[test]
fn a_rebalance_source_that_stops_answering_reports_the_failure() {
    let mut object = GetObjectReader {
        reader: Box::new(BrokenSource),
        obj_info: ObjectInfo::default(),
        clean_up_fns: Vec::new(),
        once: std::sync::Once::new(),
    };
    let mut limited = RebalanceSrcReader::new(&mut object, 8);
    let mut buffer = [0u8; 8];

    let failure = std::io::Read::read(&mut limited, &mut buffer).unwrap_err();
    assert_eq!(failure.kind(), std::io::ErrorKind::UnexpectedEof, "the copy is told why the source stopped: {failure}");
}