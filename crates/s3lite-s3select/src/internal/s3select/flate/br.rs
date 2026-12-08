use std::io::{BufReader, Read};

/// The reader the decoder pulls from: bufio.Reader of pgzip.makeReader.
pub(crate) type Br = BufReader<Box<dyn Read + Send>>;
