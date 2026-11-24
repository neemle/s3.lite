use crate::cmd::{
    ReadAt, ReaderAtShared,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use crate::it_tests::shards::constants::TOTAL;
use crate::it_tests::shards::behaviour::Behaviour;
use crate::it_tests::shards::scripted::Scripted;

/// Six scripted readers (`None` where the drive is not there) and the number of reads and closes each one saw.
pub(super) struct Shelf {
    pub(super) readers: Vec<Option<ReaderAtShared>>,
    pub(super) reads: Vec<Arc<AtomicUsize>>,
    pub(super) closes: Vec<Arc<AtomicUsize>>,
}

impl Shelf {
pub(super) fn new(shards: &[Vec<u8>], behaviours: &[Option<Behaviour>]) -> Shelf {
        let reads: Vec<Arc<AtomicUsize>> = (0..TOTAL).map(|_| Arc::default()).collect();
        let closes: Vec<Arc<AtomicUsize>> = (0..TOTAL).map(|_| Arc::default()).collect();
        let readers = behaviours
            .iter()
            .enumerate()
            .map(|(index, behaviour)| {
                behaviour.map(|behaviour| {
                    let scripted = Scripted { shard: shards[index].clone(), behaviour, reads: reads[index].clone(), closes: closes[index].clone() };
                    Arc::new(tokio::sync::Mutex::new(Box::new(scripted) as Box<dyn ReadAt>))
                })
            })
            .collect();
        Shelf { readers, reads, closes }
    }

pub(super) fn reads(&self) -> Vec<usize> {
        self.reads.iter().map(|count| count.load(Ordering::SeqCst)).collect()
    }
}
