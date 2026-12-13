//! What the drives hold, as JSON, for the judgements of the compatibility bed (scripts/compat_bed/judge.sh).
//!
//! `bed-reader structure <drive>` prints the form of every stored file, without the values that differ from run to run.
//! `bed-reader record <relative> <kms key or -> <drive>...` prints one record of the system bucket, put together from
//! the inline shards of the drives; a sealed record is opened with the key.

mod dare;
mod msgpack;
mod record;
mod structure;
mod xlmeta;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const SYSTEM_BUCKET: &str = ".minio.sys";
const USAGE: &str = "usage: bed-reader structure <drive> | record <relative> <kms key or -> <drive>...";

fn run(args: &[String]) -> Result<serde_json::Value, String> {
    match args {
        [command, drive] if command == "structure" => structure::of_drive(Path::new(drive)),
        [command, relative, kms_key, drives @ ..] if command == "record" && !drives.is_empty() => {
            let drives: Vec<PathBuf> = drives.iter().map(PathBuf::from).collect();
            let key = Some(kms_key.as_str()).filter(|key| *key != "-");
            record::report(&drives, relative, key)
        }
        _ => Err(USAGE.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("bed-reader: {error}");
            ExitCode::from(2)
        }
    }
}
