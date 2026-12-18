//! The read preference and the rebuilding of shards, which the server has and the coder has to give.

use super::support::{BLOCK, coder, on_drives, pattern};
use s3lite_stored_model::ShardState;

const PART: u64 = 100;

/// The shards a whole-part read asks: those whose damage it notices.
fn asked(prefer: &[bool]) -> Vec<usize> {
    let coder = coder(2, 2, BLOCK);
    let notices = |damaged: &usize| {
        let mut files = coder.encode_part(&pattern(PART as usize)).unwrap();
        files[*damaged][40] ^= 1;
        let read = coder.decode_range_preferring(PART, 0..PART, &on_drives(&files), prefer);
        read.unwrap().states[*damaged] == ShardState::Damaged
    };
    (0..4).filter(notices).collect()
}

#[test]
fn preferred_shards_are_asked_before_the_others() {
    assert_eq!(asked(&[]), [0, 1]);
    assert_eq!(asked(&[false, false, true, true]), [2, 3]);
    assert_eq!(asked(&[false, true, false, true]), [1, 3]);
    assert_eq!(asked(&[true, true]), [0, 1], "flags of another length are ignored");
}

#[test]
fn lost_shards_of_a_block_are_rebuilt_parity_included() {
    let coder = coder(3, 2, BLOCK);
    let chunks = coder.encode_block(&pattern(50)).unwrap();
    for lost in [[0, 1], [2, 3], [3, 4]] {
        let kept = |i: usize| (!lost.contains(&i)).then_some(chunks[i].as_slice());
        let given: Vec<_> = (0..5).map(kept).collect();
        assert_eq!(coder.rebuild_block(50, &given), Ok(chunks.clone()), "{lost:?}");
    }
}
