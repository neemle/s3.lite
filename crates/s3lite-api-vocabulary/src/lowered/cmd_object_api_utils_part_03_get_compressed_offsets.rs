//! Items lowered out of `cmd/object_api_utils/part_03_get_compressed_offsets` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::PreConditionFailed;
use anyhow::Result;
use s3lite_service_core::cmd::run_cleanups;
// GetObjectReader / PutObjReader (moved down into s3lite-types, W3 relocation R2).
pub use s3lite_types::reloc::readers::{GetObjectReader, new_put_obj_reader, PutObjReader, SealMD5CurrFn, seal_e_tag, seal_e_tag_fn};

// NewGetObjectReaderFromReader sets up a GetObjectReader with a given
// reader. This ignores any object properties.
pub async fn new_get_object_reader_from_reader(
    reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>,
    oi: ObjectInfo,
    options: &ObjectOptions,
    cleanup_fns: Vec<Box<dyn FnOnce() + Send>>,
) -> Result<GetObjectReader> {
    if let Some(precondition) = options.check_precond_fn.as_ref()
        && precondition(oi.clone()).await {
            run_cleanups(cleanup_fns);
            return Err(PreConditionFailed {}.into());
        }
    Ok(GetObjectReader {
        obj_info: oi,
        reader,
        clean_up_fns: cleanup_fns,
        once: std::sync::Once::new(),
    })
}
