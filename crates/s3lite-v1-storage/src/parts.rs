//! The records of the parts of an upload.

use crate::V1Storage;
use crate::errors::storage_error;
use s3lite_ctx::Ctx;
use s3lite_stored_model::DriveError;
use s3lite_types::cmd::ObjectPartInfo;

type Parts = Vec<Option<Box<ObjectPartInfo>>>;

/// The number a record path names, as in `part.7.meta`; 0 when it names none.
fn part_number(path: &str) -> usize {
    let name = path.rsplit('/').next().unwrap_or_default();
    name.strip_prefix("part.")
        .and_then(|rest| rest.strip_suffix(".meta"))
        .and_then(|number| number.parse().ok())
        .unwrap_or(0)
}

fn failed(number: usize, error: String) -> Option<Box<ObjectPartInfo>> {
    Some(Box::new(ObjectPartInfo { error, number, ..Default::default() }))
}

fn one_part(number: usize, record: Result<Vec<u8>, DriveError>) -> Option<Box<ObjectPartInfo>> {
    match record {
        Err(DriveError::PartFileNotFound) => failed(number, ObjectPartInfo::FILE_ABSENT.to_string()),
        Err(error) => failed(number, storage_error(error).to_string()),
        Ok(bytes) => {
            let mut part = ObjectPartInfo::default();
            match part.unmarshal_msg(&bytes) {
                Ok(_) => Some(Box::new(part)),
                Err(error) => failed(number, error.to_string()),
            }
        }
    }
}

impl V1Storage {
    /// What each record says of its part; a failure to say it is in the `error` of that part and ends nothing else.
    pub(crate) async fn part_infos(&self, ctx: &Ctx, volume: String, paths: Vec<String>) -> anyhow::Result<Parts> {
        let numbers: Vec<usize> = paths.iter().map(|path| part_number(path)).collect();
        let every = |text: String| numbers.iter().map(|number| failed(*number, text.clone())).collect::<Parts>();
        if ctx.is_cancelled() {
            return Ok(every(ctx.err().map(|error| error.to_string()).unwrap_or_default()));
        }
        let records = self
            .drive_records(volume, paths)
            .await;
        Ok(match records {
            Ok(records) => records.into_iter().zip(&numbers).map(|(record, number)| one_part(*number, record)).collect(),
            Err(error) => every(error.to_string()),
        })
    }

    async fn drive_records(&self, volume: String, paths: Vec<String>) -> anyhow::Result<Vec<Result<Vec<u8>, DriveError>>> {
        self.on_drive(move |drive| {
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            drive.read_part_records(&volume, &paths)
        })
        .await
    }
}
