use crate as s2;
use std::io::Read;
use std::path::PathBuf;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use crate::tests::Sink;
use s3lite_rt::block_on;
use crate::tests::golden::gen_go::{gen_mixed, gen_random, gen_repeat, gen_text_v};

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Plain {
    pub(super) r#gen: String,
    pub(super) size: usize,
    pub(super) seed: u64,
    #[serde(default)]
    pub(super) seg: usize,
}

impl Plain {
pub(super) fn bytes(&self) -> Vec<u8> {
        match self.r#gen.as_str() {
            "random" => gen_random(self.size, self.seed),
            "text" => gen_text_v(self.size, self.seed, 64),
            "repeat" => gen_repeat(self.size, self.seed, self.seg),
            "mixed" => gen_mixed(self.size, self.seed),
            other => panic!("unknown generator {other}"),
        }
    }
}
