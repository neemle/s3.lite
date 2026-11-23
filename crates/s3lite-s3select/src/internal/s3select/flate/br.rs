use std::io::{BufRead, BufReader, Read};

/// The reader the decoder pulls from: Go's bufio.Reader of pgzip.makeReader.
pub(crate) type Br = BufReader<Box<dyn Read + Send>>;
