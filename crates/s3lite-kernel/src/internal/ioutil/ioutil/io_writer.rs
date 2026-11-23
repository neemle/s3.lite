use std::io::Write;

// IoWriter - io.Writer
pub trait IoWriter: Write + Send {}
