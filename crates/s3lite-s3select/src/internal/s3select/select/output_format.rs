use crate::internal::s3select::{csv, json};

/// The format of the output records, with the settings of that format.
#[derive(Clone)]
pub(crate) enum OutputFormat {
    Csv(csv::WriterArgs),
    Json(json::WriterArgs),
}
