#![warn(unused_must_use)]
use crate::cmd::xl_storage_format_v2::{ErasureAlgo, INVALID_ERASURE_ALGO, LAST_ERASURE_ALGO, REED_SOLOMON};

// func _() { var x [1]struct{}; _ = x[invalidErasureAlgo-0] ... } compile-time constant checks
const _: () = {
    assert!(INVALID_ERASURE_ALGO.0 == 0);
    assert!(REED_SOLOMON.0 == 1);
    assert!(LAST_ERASURE_ALGO.0 == 2);
};

const _ERASURE_ALGO_NAME: &str = "invalidErasureAlgoReedSolomonlastErasureAlgo";

const _ERASURE_ALGO_INDEX: [u8; 4] = [0, 18, 29, 44];

impl ErasureAlgo {
    pub fn string(&self) -> String {
        let i = *self;
        let index = (i.0 as i64 - 0) as usize;
        if index >= _ERASURE_ALGO_INDEX.len() - 1 {
            return "ErasureAlgo(".to_string() + &(i.0 as i64).to_string() + ")";
        }
        _ERASURE_ALGO_NAME[_ERASURE_ALGO_INDEX[index] as usize.._ERASURE_ALGO_INDEX[index + 1] as usize].to_string()
    }
}
