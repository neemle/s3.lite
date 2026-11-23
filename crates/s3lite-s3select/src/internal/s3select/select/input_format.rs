use crate::internal::s3select::{csv, json, parquet};

/// The format of the input records, with the settings of that format.
#[derive(Clone)]
pub(crate) enum InputFormat {
    Csv(csv::ReaderArgs),
    Json(json::ReaderArgs),
    Parquet(parquet::ReaderArgs),
}
