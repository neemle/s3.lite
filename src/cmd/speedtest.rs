//! PORT OF go-src/cmd/speedtest.go (308 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::internal::auth;
use crate::internal::ioutil as xioutil;
use crate::madmin;
// TODO(port): github.com/minio/dperf/pkg/dperf -> crate::vendor::dperf
use crate::vendor::dperf;

pub const speedTest: &str = "speedtest";

#[derive(Clone, Default)]
pub struct speedTestOpts {
    pub objectSize: isize,
    pub concurrencyStart: isize,
    pub concurrency: isize,
    pub duration: Duration,
    pub autotune: bool,
    pub storageClass: String,
    pub bucketName: String,
    pub enableSha256: bool,
    pub enableMultipart: bool,
    pub creds: auth::Credentials,
}

// Get the max throughput and iops numbers.
pub fn objectSpeedTest(ctx: impl crate::vendor::context::AsCtx, opts: speedTestOpts) -> mpsc::Receiver<madmin::SpeedTestResult> {
        let ctx: tokio_util::sync::CancellationToken = crate::vendor::context::AsCtx::as_ctx(&ctx).token.clone();
    let (ch, rx) = mpsc::channel::<madmin::SpeedTestResult>(1);
    tokio::spawn(async move {
        // defer xioutil.SafeClose(ch) -- sender dropped at end of task

        let mut concurrency: isize = opts.concurrencyStart;

        if opts.autotune {
            // if we have less drives than concurrency then choose
            // only the concurrency to be number of drives to start
            // with - since default '32' might be big and may not
            // complete in total time of 10s.
            if (globalEndpoints.read().NEndpoints() as isize) < concurrency {
                concurrency = globalEndpoints.read().NEndpoints() as isize;
            }

            // Check if we have local disks per pool less than
            // the concurrency make sure we choose only the "start"
            // concurrency to be equal to the lowest number of
            // local disks per server.
            for localDiskCount in globalEndpoints.read().NLocalDisksPathsPerPool() {
                let localDiskCount = localDiskCount as isize;
                if localDiskCount < concurrency {
                    concurrency = localDiskCount;
                }
            }

            // Any concurrency less than '4' just stick to '4' concurrent
            // operations for now to begin with.
            if concurrency < 4 {
                concurrency = 4;
            }

            // if GOMAXPROCS is set to a lower value then choose to use
            // concurrency == GOMAXPROCS instead.
            let gomaxprocs = std::thread::available_parallelism().map(|n| n.get() as isize).unwrap_or(1);
            if gomaxprocs < concurrency {
                concurrency = gomaxprocs;
            }
        }

        let mut throughputHighestGet = 0u64;
        let mut throughputHighestPut = 0u64;
        let mut throughputHighestResults: Vec<SpeedTestResult> = Vec::new();

        macro_rules! sendResult {
            () => {{
                let mut result = madmin::SpeedTestResult::default();

                let durationSecs = opts.duration.as_secs_f64();

                result.GETStats.ThroughputPerSec = throughputHighestGet / (durationSecs as u64);
                result.GETStats.ObjectsPerSec = throughputHighestGet / (opts.objectSize as u64) / (durationSecs as u64);
                result.PUTStats.ThroughputPerSec = throughputHighestPut / (durationSecs as u64);
                result.PUTStats.ObjectsPerSec = throughputHighestPut / (opts.objectSize as u64) / (durationSecs as u64);
                let mut totalUploadTimes = madmin::TimeDurations::default();
                let mut totalDownloadTimes = madmin::TimeDurations::default();
                let mut totalDownloadTTFB = madmin::TimeDurations::default();
                for i in 0..throughputHighestResults.len() {
                    let mut errStr = String::new();
                    if throughputHighestResults[i].Error != "" {
                        errStr = throughputHighestResults[i].Error.clone();
                    }

                    // if the default concurrency yields zero results, throw an error.
                    if throughputHighestResults[i].Downloads == 0 && opts.concurrencyStart == concurrency {
                        errStr = format!(
                            "no results for downloads upon first attempt, concurrency {} and duration {}",
                            opts.concurrencyStart, crate::domain::kernel::time::DurationString(opts.duration)
                        );
                    }

                    // if the default concurrency yields zero results, throw an error.
                    if throughputHighestResults[i].Uploads == 0 && opts.concurrencyStart == concurrency {
                        errStr = format!(
                            "no results for uploads upon first attempt, concurrency {} and duration {}",
                            opts.concurrencyStart, crate::domain::kernel::time::DurationString(opts.duration)
                        );
                    }

                    result.PUTStats.Servers.push(madmin::SpeedTestStatServer {
                        Endpoint: throughputHighestResults[i].Endpoint.clone(),
                        ThroughputPerSec: throughputHighestResults[i].Uploads / (durationSecs as u64),
                        ObjectsPerSec: throughputHighestResults[i].Uploads / (opts.objectSize as u64) / (durationSecs as u64),
                        Err: errStr.clone(),
                        ..Default::default()
                    });

                    result.GETStats.Servers.push(madmin::SpeedTestStatServer {
                        Endpoint: throughputHighestResults[i].Endpoint.clone(),
                        ThroughputPerSec: throughputHighestResults[i].Downloads / (durationSecs as u64),
                        ObjectsPerSec: throughputHighestResults[i].Downloads / (opts.objectSize as u64) / (durationSecs as u64),
                        Err: errStr.clone(),
                        ..Default::default()
                    });

                    totalUploadTimes.extend(throughputHighestResults[i].UploadTimes.iter().cloned());
                    totalDownloadTimes.extend(throughputHighestResults[i].DownloadTimes.iter().cloned());
                    totalDownloadTTFB.extend(throughputHighestResults[i].DownloadTTFB.iter().cloned());
                }

                result.PUTStats.Response = totalUploadTimes.Measure();
                result.GETStats.Response = totalDownloadTimes.Measure();
                result.GETStats.TTFB = totalDownloadTTFB.Measure();

                result.Size = opts.objectSize;
                result.Disks = globalEndpoints.read().NEndpoints();
                result.Servers = (globalNotificationSys.peerClients.len() + 1) as isize;
                result.Version = Version.to_string();
                result.Concurrent = concurrency;

                tokio::select! {
                    _ = ch.send(result) => {}
                    _ = ctx.cancelled() => {
                        return;
                    }
                }
            }};
        }

        loop {
            if ctx.is_cancelled() {
                // If the client got disconnected stop the speedtest.
                return;
            }

            let sopts = speedTestOpts {
                objectSize: opts.objectSize,
                concurrency: concurrency,
                duration: opts.duration,
                storageClass: opts.storageClass.clone(),
                bucketName: opts.bucketName.clone(),
                enableSha256: opts.enableSha256,
                enableMultipart: opts.enableMultipart,
                creds: opts.creds.clone(),
                ..Default::default()
            };

            let mut results = globalNotificationSys.SpeedTest(&crate::vendor::context::Context::from(&ctx), sopts).await;
            results.sort_by(|a, b| a.Endpoint.cmp(&b.Endpoint));

            let mut totalPut = 0u64;
            let mut totalGet = 0u64;
            for result in results.iter() {
                totalPut += result.Uploads;
                totalGet += result.Downloads;
            }

            if totalGet < throughputHighestGet {
                // Following check is for situations
                // when Writes() scale higher than Reads()
                // - practically speaking this never happens
                // and should never happen - however it has
                // been seen recently due to hardware issues
                // causes Reads() to go slower than Writes().
                //
                // Send such results anyways as this shall
                // expose a problem underneath.
                if totalPut > throughputHighestPut {
                    throughputHighestResults = results.clone();
                    throughputHighestPut = totalPut;
                    // let the client see lower value as well
                    throughputHighestGet = totalGet;
                }
                sendResult!();
                break;
            }

            // We break if we did not see 2.5% growth rate in total GET
            // requests, we have reached our peak at this point.
            let doBreak = ((totalGet.wrapping_sub(throughputHighestGet)) as f64) / (totalGet as f64) < 0.025;

            throughputHighestGet = totalGet;
            throughputHighestResults = results.clone();
            throughputHighestPut = totalPut;

            if doBreak {
                sendResult!();
                break;
            }

            for result in results.iter() {
                if result.Error != "" {
                    // Break out on errors.
                    sendResult!();
                    return;
                }
            }

            sendResult!();
            if !opts.autotune {
                break;
            }

            // Try with a higher concurrency to see if we get better throughput
            concurrency += (concurrency + 1) / 2;
        }
    });
    rx
}

pub async fn driveSpeedTest(ctx: impl crate::vendor::context::AsCtx, opts: madmin::DriveSpeedTestOpts) -> madmin::DriveSpeedTestResult {
        let ctx: tokio_util::sync::CancellationToken = crate::vendor::context::AsCtx::as_ctx(&ctx).token.clone();
    let perf = dperf::DrivePerf {
        Serial: opts.Serial,
        BlockSize: opts.BlockSize,
        FileSize: opts.FileSize,
    };

    let localPaths = globalEndpoints.read().LocalDisksPaths();
    let mut ignoredPaths: Vec<String> = Vec::new();
    let paths = (|| -> Vec<String> {
        let mut tmpPaths: Vec<String> = Vec::new();
        for lp in localPaths.iter() {
            if Lstat(&pathJoin(&[lp.as_str(), minioMetaBucket, formatConfigFile])).is_ok() {
                tmpPaths.push(pathJoin(&[lp.as_str(), minioMetaTmpBucket]));
            } else {
                // Use dperf on only formatted drives.
                ignoredPaths.push(lp.clone());
            }
        }
        tmpPaths
    })();

    let mut scheme = "http";
    if globalIsTLS.load(std::sync::atomic::Ordering::SeqCst) {
        scheme = "https";
    }

    // Go: (&url.URL{Scheme: scheme, Host: globalLocalNodeName}).String() -- no path, so no trailing slash
    let endpoint = format!("{}://{}", scheme, globalLocalNodeName.read());

    let (perfs, err) = perf.Run(ctx, paths).await;
    madmin::DriveSpeedTestResult {
        Endpoint: endpoint,
        Version: Version.to_string(),
        DrivePerf: (|| -> Vec<madmin::DrivePerf> {
            let mut results: Vec<madmin::DrivePerf> = Vec::new();
            for (idx, r) in perfs.iter().enumerate() {
                let result = madmin::DrivePerf {
                    Path: localPaths[idx].clone(),
                    ReadThroughput: r.ReadThroughput,
                    WriteThroughput: r.WriteThroughput,
                    Error: (|| -> String {
                        if let Some(e) = &r.Error {
                            return e.to_string();
                        }
                        String::new()
                    })(),
                };
                results.push(result);
            }
            for inp in ignoredPaths.iter() {
                results.push(madmin::DrivePerf {
                    Path: inp.clone(),
                    Error: errFaultyDisk.to_string(),
                    ..Default::default()
                });
            }
            results
        })(),
        Error: (|| -> String {
            if let Some(e) = &err {
                return e.to_string();
            }
            String::new()
        })(),
    }
}
