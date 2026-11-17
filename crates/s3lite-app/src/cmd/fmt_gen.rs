//! PORT OF go-src/cmd/fmt-gen.go (119 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;
use s3lite_api::vendor::klauspost_zip as zip; // github.com/klauspost/compress/zip
use s3lite_kernel::domain::kernel::gojson;
use once_cell::sync::Lazy;
use std::path::PathBuf;

// fatal prints the message to stderr and exits with status 1 (Go log.Fatal).
fn fatal(msg: impl std::fmt::Display) -> ! {
    eprintln!("{}", msg);
    std::process::exit(1)
}

pub fn fmtGenMain(app: App, ctxt: &StartArgs, deploymentID: &str) {
    let deploymentID = deploymentID.to_string();
    // TODO(port): globalServerCtxt is a mutable global (Go passes &globalServerCtxt)
    let err = buildServerCtxt(ctxt, &mut app.rt.server_ctxt.write());
    if let Err(err) = err {
        fatal(err);
    }
    handleCommonArgs(app, app.rt.server_ctxt.read().clone());
    let (pools, _) = match s3lite_services::envs::types_env::withEndpointCtx(app, |srv| createServerEndpoints(&app.rt.srv_addr.read(), &app.rt.server_ctxt.read().Layout.pools, app.rt.server_ctxt.read().Layout.legacy, srv)) {
        Ok(v) => v,
        Err(err) => {
            fatal(err);
        }
    };

    let zipFile = match std::fs::File::create("format.json.zip") {
        Ok(f) => f,
        Err(err) => {
            fatal(format!("failed to create format.json.zip: {}", err));
        }
    };
    // defer zipFile.Close()  -- dropped at end of scope
    let mut fmtZipW = zip::NewWriter(zipFile);
    // defer fmtZipW.Close()
    let _closeZip = scopeguard::guard((), |_| {});
    for pool in pools.iter() { // for each pool
        let (setCount, setDriveCount) = (pool.SetCount, pool.DrivesPerSet);
        let mut format = newFormatErasureV3(setCount, setDriveCount);
        format.ID = deploymentID.clone();
        for i in 0..setCount { // for each erasure set
            for j in 0..setDriveCount {
                let mut newFormat = format.Clone();
                newFormat.Erasure.This = format.Erasure.Sets[i][j].clone();
                if deploymentID != "" {
                    newFormat.ID = deploymentID.clone();
                }
                let drive = &pool.Endpoints[i * setDriveCount + j];
                let fmtBytes = match gojson::to_vec(&newFormat).map_err(anyhow::Error::from) {
                    Ok(b) => b,
                    Err(err) => {
                        //nolint:gocritic
                        fatal(format!("failed to marshal format.json for {}: {}", drive.String(), err));
                    }
                };
                let fmtJSON = PathBuf::from(&drive.Host).join(&drive.Path).join(sysMetaBucket).join("format.json");
                let _ = embedFileInZip(&mut fmtZipW, &fmtJSON.to_string_lossy(), &fmtBytes, FileMode(0o600)); // Go ignores the returned error
            }
        }
    }
    let _ = fmtZipW.Close(); // Go ignores the returned error
}
