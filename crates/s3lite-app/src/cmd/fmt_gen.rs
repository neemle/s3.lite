//! PORT OF go-src/cmd/fmt-gen.go (119 lines)
#![warn(unused_must_use)]
use super::*;
use s3lite_kernel::domain::kernel::gojson;
use std::path::PathBuf;

// fatal prints the message to stderr and exits with status 1 (Go log.Fatal).
fn fatal(message: impl std::fmt::Display) -> ! {
    eprintln!("{message}");
    std::process::exit(1)
}

pub(crate) fn fmt_gen_main(app: App, ctxt: &StartArgs, deployment_id: &str) {
    init_sys_dirs(app);
    let deployment_id = deployment_id.to_string();
    // TODO(port): globalServerCtxt is a mutable global (Go passes &globalServerCtxt)
    let err = build_server_ctxt(ctxt, &mut app.rt.server_ctxt.write());
    if let Err(err) = err {
        fatal(err);
    }
    handle_common_args(app, app.rt.server_ctxt.read().clone());
    let (pools, _) = match s3lite_services::envs::types_env::with_endpoint_ctx(app, |server| create_server_endpoints(&app.rt.srv_addr.read(), &app.rt.server_ctxt.read().layout.pools, app.rt.server_ctxt.read().layout.legacy, server)) {
        Ok(v) => v,
        Err(err) => {
            fatal(err);
        }
    };

    let zip_file = match std::fs::File::create("format.json.zip") {
        Ok(f) => f,
        Err(err) => {
            fatal(format!("failed to create format.json.zip: {err}"));
        }
    };
    // defer zipFile.Close()  -- dropped at end of scope
    let mut fmt_zip_w = ZipOut::new(Box::new(zip_file));
    // defer fmtZipW.close()
    let _close_zip = scopeguard::guard((), |_| {});
    for pool in pools.iter() { // for each pool
        let (set_count, set_drive_count) = (pool.set_count, pool.drives_per_set);
        let mut format = new_format_erasure_v3(set_count, set_drive_count);
        format.format_meta_v1.id = deployment_id.clone();
        for i in 0..set_count { // for each erasure set
            for j in 0..set_drive_count {
                let mut new_format = format.duplicate();
                new_format.erasure.this = format.erasure.sets[i][j].clone();
                if deployment_id != "" {
                    new_format.format_meta_v1.id = deployment_id.clone();
                }
                let drive = &pool.endpoints[i * set_drive_count + j];
                let fmt_bytes = match gojson::to_vec(&new_format).map_err(anyhow::Error::from) {
                    Ok(b) => b,
                    Err(err) => {
                        //nolint:gocritic
                        fatal(format!("failed to marshal format.json for {}: {}", drive.string(), err));
                    }
                };
                let fmt_json = PathBuf::from(&drive.host).join(&drive.path).join(app.rt.sys_dirs().meta()).join("format.json");
                let _ = embed_file_in_zip(&mut fmt_zip_w, &fmt_json.to_string_lossy(), &fmt_bytes, FileMode(0o600)); // Go ignores the returned error
            }
        }
    }
    let _ = fmt_zip_w.close(); // Go ignores the returned error
}
