use s3lite_stored_model::{DriveFormat, DrivePosition, LayoutError};

pub(crate) fn decode(_record: &[u8]) -> Result<DriveFormat, LayoutError> {
    unimplemented!()
}

pub(crate) fn encode(_format: &DriveFormat) -> Result<Vec<u8>, LayoutError> {
    unimplemented!()
}

pub(crate) fn position(_format: &DriveFormat) -> Result<DrivePosition, LayoutError> {
    unimplemented!()
}
