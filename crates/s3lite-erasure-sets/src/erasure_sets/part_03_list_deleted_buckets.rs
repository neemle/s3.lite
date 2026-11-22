use s3lite_service_core::cmd::ErasureSets;
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_service_core::cmd::ObjectIO;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::readers::PutObjReader;
use s3lite_service_core::cmd::ReadRequest;
use s3lite_service_core::cmd::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ctx::Ctx;
use s3lite_admin_types;


// --- Object Operations ---





/*

All disks online
-----------------
- All Unformatted - format all and return success.
- Some Unformatted - format all and return success.
- Any JBOD inconsistent - return failure
- Some are corrupt (missing format.json) - return failure
- Any unrecognized disks - return failure

Some disks are offline and we have quorum.
-----------------
- Some unformatted - format all and return success,
  treat disks offline as corrupted.
- Any JBOD inconsistent - return failure
- Some are corrupt (missing format.json)
- Any unrecognized disks - return failure

No read quorum
-----------------
failure for all cases.

// Pseudo code for managing `format.json`.

// Generic checks.
if (no quorum) return error
if (any disk is corrupt) return error // Always error
if (jbod inconsistent) return error // Always error.
if (disks not recognized) // Always error.

// Specific checks.
if (all disks online)
  if (all disks return format.json)
     if (jbod consistent)
        if (all disks recognized)
          return
  else
     if (all disks return format.json not found)
        return error
     else (some disks return format.json not found)
        (heal format)
        return
     fi
   fi
else
   if (some disks return format.json not found)
        // Offline disks are marked as dead.
        (heal format) // Offline disks should be marked as dead.
        return success
   fi
fi
*/


// Go: *erasureSets is passed as an objectIO (GetObjectNInfo/PutObject), e.g. to load and save rebalance metadata.
#[async_trait::async_trait]
impl ObjectIO for ErasureSets {
    fn store_sys_dirs(&self) -> &SysDirs {
        self.sys()
    }
    async fn get_object_n_info(&self, _ctx: &tokio_util::sync::CancellationToken, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        ErasureSets::get_object_n_info(self, object, request.rs.as_ref(), &request.headers, options).await
    }
    async fn put_object(&self, _ctx: &tokio_util::sync::CancellationToken, object: ObjectRef<'_>, data: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        ErasureSets::put_object(self, object, data, options).await
    }
}
