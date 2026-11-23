use crate::prelude::*;
use crate::*;
use crate::admin_types;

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

pub fn formats_to_drives_info(endpoints: &Endpoints, formats: &[Option<FormatErasureV3>], s_errs: &[Option<Error>]) -> Vec<admin_types::HealDriveInfo> {
    let mut before_drives: Vec<admin_types::HealDriveInfo> = vec![admin_types::HealDriveInfo::default(); endpoints.len()];
    // Existing formats are available (i.e. ok), so save it in
    // result, also populate disks to be healed.
    for (i, format) in formats.iter().enumerate() {
        let drive = endpoints.get_string(i as i64);
        let mut state = admin_types::DRIVE_STATE_CORRUPT.to_string();
        if format.is_some() {
            state = admin_types::DRIVE_STATE_OK.to_string();
        } else if s_errs[i].as_ref().is_some_and(|error| error.to_string() == StorageError::UnformattedDisk.to_string()) {
            state = admin_types::DRIVE_STATE_MISSING.to_string();
        } else if s_errs[i].as_ref().is_some_and(|error| error.to_string() == StorageError::DiskNotFound.to_string()) {
            state = admin_types::DRIVE_STATE_OFFLINE.to_string();
        }
        before_drives[i] = admin_types::HealDriveInfo {
            uuid: (|| -> String {
                if let Some(format) = format {
                    return format.erasure.this.clone();
                }
                String::new()
            })(),
            endpoint: drive,
            state: state,
            ..Default::default()
        };
    }

    before_drives
}
