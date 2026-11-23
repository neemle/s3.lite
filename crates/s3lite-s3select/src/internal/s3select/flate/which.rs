use std::io::{BufRead, BufReader, Read};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    Fixed,
    Lit,
    Dist,
}
