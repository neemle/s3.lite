//! PORT OF go-src/cmd/peer-s3-server.go (309 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::madmin;
use parking_lot::RwLock as PLRwLock;
use crate::pkg::sync::errgroup;
use crate::vendor::context::{self, Context};
use crate::vendor::errors;
use crate::vendor::xsync;

// clone of an error value (anyhow::Error is not Clone)
fn cloneErr(e: &Option<Error>) -> Option<Error> {
    e.as_ref().map(|e| OwnedErr(&e))
}

pub const peerS3Bucket: &str = "bucket";
pub const peerS3BucketDeleted: &str = "bucket-deleted";
pub const peerS3BucketDryRun: &str = "dry-run";
pub const peerS3BucketForceCreate: &str = "force-create";
pub const peerS3BucketForceDelete: &str = "force-delete";

pub async fn healBucketLocal(ctx: &Context, bucket: &str, opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
    let localDrives = {
        let _g = globalLocalDrivesMu.read();
        cloneDrives(&globalLocalDrivesMap)
    };

    // Initialize sync waitgroup.
    let g = errgroup::WithNErrs(localDrives.len());

    // Disk states slices
    let beforeState: Arc<parking_lot::Mutex<Vec<String>>> = Arc::new(parking_lot::Mutex::new(vec![String::new(); localDrives.len()]));
    let afterState: Arc<parking_lot::Mutex<Vec<String>>> = Arc::new(parking_lot::Mutex::new(vec![String::new(); localDrives.len()]));

    // Make a volume entry on all underlying storage disks.
    for index in 0..localDrives.len() {
        let localDrive = localDrives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let beforeState = beforeState.clone();
        let afterState = afterState.clone();
        g.Go(async move {
            let localDrive = match localDrive {
                None => {
                    beforeState.lock()[index] = madmin::DriveStateOffline.to_string();
                    afterState.lock()[index] = madmin::DriveStateOffline.to_string();
                    return Err(StorageError::DiskNotFound.into());
                }
                Some(d) => d,
            };

            beforeState.lock()[index] = madmin::DriveStateOk.to_string();
            afterState.lock()[index] = madmin::DriveStateOk.to_string();

            if bucket == sysReservedBucket {
                return Ok(());
            }

            let serr = localDrive.StatVol(&ctx, bucket.to_string()).await;
            if let Err(serr) = serr {
                if s3lite_errkit::has(&serr, &StorageError::DiskNotFound) {
                    beforeState.lock()[index] = madmin::DriveStateOffline.to_string();
                    afterState.lock()[index] = madmin::DriveStateOffline.to_string();
                    return Err(serr);
                }
                if !s3lite_errkit::has(&serr, &StorageError::VolumeNotFound) {
                    beforeState.lock()[index] = madmin::DriveStateCorrupt.to_string();
                    afterState.lock()[index] = madmin::DriveStateCorrupt.to_string();
                    return Err(serr);
                }

                beforeState.lock()[index] = madmin::DriveStateMissing.to_string();
                afterState.lock()[index] = madmin::DriveStateMissing.to_string();

                return Err(serr);
            }
            Ok(())
        }, index);
    }

    let mut errs = g.Wait().await;

    // Initialize heal result info
    let mut res = madmin::HealResultItem {
        Type: madmin::HealItemBucket,
        Bucket: bucket.to_string(),
        DiskCount: localDrives.len(),
        SetCount: -1, // explicitly set an invalid value -1, for bucket heal scenario
        ..Default::default()
    };

    // mutate only if not a dry-run
    if opts.DryRun {
        return Ok(res);
    }

    let beforeStateV = beforeState.lock().clone();
    for i in 0..beforeStateV.len() {
        res.Before.Drives.push(madmin::HealDriveInfo {
            UUID: String::new(),
            Endpoint: localDrives[i].as_ref().unwrap().Endpoint().String(),
            State: beforeStateV[i].clone(),
        });
    }

    // check dangling and delete bucket only if its not a meta bucket
    if !isSysMetaBucketName(bucket) && !isAllBucketsNotFound(&errs) && opts.Remove {
        let g = errgroup::WithNErrs(localDrives.len());
        for index in 0..localDrives.len() {
            let localDrive = localDrives[index].clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            g.Go(async move {
                let localDrive = match localDrive {
                    None => return Err(StorageError::DiskNotFound.into()),
                    Some(d) => d,
                };
                let _ = localDrive.DeleteVol(&ctx, bucket.to_string(), false).await;
                Ok(())
            }, index);
        }

        g.Wait().await;
    }

    // Create the lost volume only if its not marked for delete
    if !opts.Remove {
        // Initialize sync waitgroup.
        let g = errgroup::WithNErrs(localDrives.len());

        // Make a volume entry on all underlying storage disks.
        for index in 0..localDrives.len() {
            let localDrive = localDrives[index].clone();
            let ctx = ctx.clone();
            let bucket = bucket.to_string();
            let beforeState = beforeState.clone();
            let afterState = afterState.clone();
            let errIndex = cloneErr(&errs[index]);
            g.Go(async move {
                if beforeState.lock()[index] == madmin::DriveStateMissing {
                    let err = localDrive.unwrap().MakeVol(&ctx, bucket.to_string()).await;
                    if err.is_ok() {
                        afterState.lock()[index] = madmin::DriveStateOk.to_string();
                    }
                    return err;
                }
                match errIndex {
                    None => Ok(()),
                    Some(e) => Err(e),
                }
            }, index);
        }

        errs = g.Wait().await;
    }

    let afterStateV = afterState.lock().clone();
    for i in 0..afterStateV.len() {
        res.After.Drives.push(madmin::HealDriveInfo {
            UUID: String::new(),
            Endpoint: localDrives[i].as_ref().unwrap().Endpoint().String(),
            State: afterStateV[i].clone(),
        });
    }
    Ok(res)
}

pub async fn listBucketsLocal(ctx: &Context, opts: BucketOptions) -> Result<Vec<BucketInfo>> {
    let localDrives = {
        let _g = globalLocalDrivesMu.read();
        cloneDrives(&globalLocalDrivesMap)
    };

    let quorum = localDrives.len() / 2;

    let mut buckets: Vec<BucketInfo> = Vec::with_capacity(32);
    let healBuckets = xsync::NewMapOf::<String, VolInfo>();

    // lists all unique buckets across drives.
    listAllBuckets(ctx, &localDrives, &healBuckets, quorum as i64).await?;

    // include deleted buckets in listBuckets output
    let deletedBuckets = xsync::NewMapOf::<String, VolInfo>();

    if opts.Deleted {
        // lists all deleted buckets across drives.
        listDeletedBuckets(ctx, &localDrives, &deletedBuckets, quorum).await?;
    }

    healBuckets.Range(|_: &String, volInfo: &VolInfo| -> bool {
        let mut bi = BucketInfo {
            Name: volInfo.Name.clone(),
            Created: volInfo.Created,
            ..Default::default()
        };
        let (vi, ok) = deletedBuckets.Load(&volInfo.Name);
        if ok {
            bi.Deleted = vi.Created;
        }
        buckets.push(bi);
        true
    });

    deletedBuckets.Range(|_: &String, v: &VolInfo| -> bool {
        if !healBuckets.Load(&v.Name).1 {
            buckets.push(BucketInfo {
                Name: v.Name.clone(),
                Deleted: v.Created,
                ..Default::default()
            });
        }
        true
    });

    Ok(buckets)
}

pub fn cloneDrives(drives: &PLRwLock<HashMap<String, Arc<dyn StorageAPI>>>) -> Vec<Option<Arc<dyn StorageAPI>>> {
    let drives = drives.read();
    let mut copyDrives: Vec<Option<Arc<dyn StorageAPI>>> = Vec::with_capacity(drives.len());
    for (_, drive) in drives.iter() {
        copyDrives.push(Some(drive.clone()));
    }
    copyDrives
}

pub async fn getBucketInfoLocal(ctx: &Context, bucket: &str, opts: BucketOptions) -> Result<BucketInfo> {
    let localDrives = {
        let _g = globalLocalDrivesMu.read();
        cloneDrives(&globalLocalDrivesMap)
    };

    let g = errgroup::WithNErrs(localDrives.len()).WithConcurrency(32);
    let bucketsInfo: Arc<parking_lot::Mutex<Vec<BucketInfo>>> = Arc::new(parking_lot::Mutex::new(vec![BucketInfo::default(); localDrives.len()]));

    // Make a volume entry on all underlying storage disks.
    for index in 0..localDrives.len() {
        let localDrive = localDrives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let opts = opts.clone();
        let bucketsInfo = bucketsInfo.clone();
        g.Go(async move {
            let localDrive = match localDrive {
                None => return Err(StorageError::DiskNotFound.into()),
                Some(d) => d,
            };
            let volInfo = match localDrive.StatVol(&ctx, bucket.to_string()).await {
                Err(err) => {
                    if opts.Deleted {
                        let dvi = localDrive.StatVol(&ctx, (pathJoin(&[sysMetaBucket, bucketMetaPrefix, deletedBucketsPrefix, &bucket])).to_string()).await;
                        match dvi {
                            Err(derr) => return Err(err),
                            Ok(dvi) => {
                                bucketsInfo.lock()[index] = BucketInfo { Name: bucket.clone(), Deleted: dvi.Created, ..Default::default() };
                                return Ok(());
                            }
                        }
                    }
                    return Err(err);
                }
                Ok(v) => v,
            };

            bucketsInfo.lock()[index] = BucketInfo { Name: bucket.clone(), Created: volInfo.Created, ..Default::default() };
            Ok(())
        }, index);
    }

    let errs = g.Wait().await;
    let ignored: Vec<&dyn crate::vendor::errors::ErrTarget> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn crate::vendor::errors::ErrTarget).collect();
    if let Some(err) = reduceReadQuorumErrs(ctx, &errs, &ignored, (localDrives.len() / 2) as i64) {
        return Err(err);
    }

    let bucketsInfo = bucketsInfo.lock().clone();
    let mut bucketInfo = BucketInfo::default();
    for (i, err) in errs.iter().enumerate() {
        if err.is_none() {
            bucketInfo = bucketsInfo[i].clone();
            break;
        }
    }

    Ok(bucketInfo)
}

pub async fn deleteBucketLocal(ctx: &Context, bucket: &str, opts: DeleteBucketOptions) -> Result<()> {
    let localDrives = {
        let _g = globalLocalDrivesMu.read();
        cloneDrives(&globalLocalDrivesMap)
    };

    let g = errgroup::WithNErrs(localDrives.len()).WithConcurrency(32);

    // Make a volume entry on all underlying storage disks.
    for index in 0..localDrives.len() {
        let localDrive = localDrives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let opts = opts.clone();
        g.Go(async move {
            let localDrive = match localDrive {
                None => return Err(StorageError::DiskNotFound.into()),
                Some(d) => d,
            };
            localDrive.DeleteVol(&ctx, bucket.to_string(), opts.Force).await
        }, index);
    }

    let waited = g.Wait().await;
    let ignored: Vec<&dyn crate::vendor::errors::ErrTarget> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn crate::vendor::errors::ErrTarget).collect();
    match reduceWriteQuorumErrs(ctx, &waited, &ignored, ((localDrives.len() / 2) + 1) as i64) {
        None => Ok(()),
        Some(e) => Err(e),
    }
}

pub async fn makeBucketLocal(ctx: &Context, bucket: &str, opts: MakeBucketOptions) -> Result<()> {
    let localDrives = {
        let _g = globalLocalDrivesMu.read();
        cloneDrives(&globalLocalDrivesMap)
    };

    let g = errgroup::WithNErrs(localDrives.len()).WithConcurrency(32);

    // Make a volume entry on all underlying storage disks.
    for index in 0..localDrives.len() {
        let localDrive = localDrives[index].clone();
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let opts = opts.clone();
        g.Go(async move {
            let localDrive = match localDrive {
                None => return Err(StorageError::DiskNotFound.into()),
                Some(d) => d,
            };
            let err = localDrive.MakeVol(&ctx, bucket.to_string()).await;
            if let Err(e) = &err {
                if opts.ForceCreate && s3lite_errkit::has(e, &StorageError::VolumeExists) {
                    // No need to return error when force create was
                    // requested.
                    return Ok(());
                }
            }
            err
        }, index);
    }

    let errs = g.Wait().await;
    let ignored: Vec<&dyn crate::vendor::errors::ErrTarget> = bucketOpIgnoredErrs.iter().map(|e| e as &dyn crate::vendor::errors::ErrTarget).collect();
    match reduceWriteQuorumErrs(ctx, &errs, &ignored, ((localDrives.len() / 2) + 1) as i64) {
        None => Ok(()),
        Some(e) => Err(e),
    }
}
