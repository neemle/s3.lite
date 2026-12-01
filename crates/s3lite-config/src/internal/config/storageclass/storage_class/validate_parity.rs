use anyhow::anyhow;
use crate::prelude::{Error, Result};
use crate::internal::config;
use crate::pkg::env;
use crate::internal::config::storageclass::storage_class::constants::{CLASS_RRS, CLASS_STANDARD, DEFAULT_KVS, DEFAULT_RRS_PARITY, INLINE_BLOCK, INLINE_BLOCK_ENV, KI_BYTE, LOG_ONCE_HOOK, OPTIMIZE, OPTIMIZE_ENV, RRS, RRS_ENV, SCHEME_PREFIX, STANDARD, STANDARD_ENV};
use crate::internal::config::storageclass::storage_class::StorageClass;
use crate::internal::config::storageclass::storage_class::Config;
use crate::internal::config::storageclass::storage_class::LogOnceFn;

// IsValid - returns true if input string is a valid
// storage class kind supported.
pub fn is_valid(sc: &str) -> bool {
    sc == RRS || sc == STANDARD
}

// Parses given storageClassEnv and returns a storageClass structure.
// Supported Storage Class format is "Scheme:Number of parity drives".
// Currently only supported scheme is "EC".
pub fn parse_storage_class(storage_class_env: &str) -> Result<StorageClass> {
    let parts: Vec<&str> = storage_class_env.split(':').collect();

    // only two elements allowed in the string - "scheme" and "number of parity drives"
    if parts.len() > 2 {
        return Err(config::err_storage_class_value(None).msg(&format!("{}{}", "Too many sections in ", storage_class_env)).into());
    } else if parts.len() < 2 {
        return Err(config::err_storage_class_value(None).msg(&format!("{}{}", "Too few sections in ", storage_class_env)).into());
    }

    // only allowed scheme is "EC"
    if parts[0] != SCHEME_PREFIX {
        return Err(config::err_storage_class_value(None).msg(&format!("Unsupported scheme {}. Supported scheme is EC", parts[0])).into());
    }

    // Number of parity drives should be integer
    let parity_drives: i32 = match parts[1].parse::<i32>() {
        Ok(parity) => parity,
        Err(err) => {
            let err: anyhow::Error = err.into();
            return Err(config::err_storage_class_value(Some(&err)).into());
        }
    };
    if parity_drives < 0 {
        return Err(config::err_storage_class_value(None).msg(&format!("Unsupported parity value {} provided", parts[1])).into());
    }
    Ok(StorageClass {
        parity: parity_drives,
    })
}

// ValidateParity validate standard storage class parity.
pub fn validate_parity(ss_parity: i32, set_drive_count: i32) -> Result<()> {
    // minParityDrives is 0, so a parity below it cannot occur.
    if ss_parity > set_drive_count / 2 {
        return Err(anyhow!("parity {} should be less than or equal to {}", ss_parity, set_drive_count / 2));
    }

    Ok(())
}

// Validates the parity drives.
pub fn validate_both_parities(ss_parity: i32, rrs_parity: i32, set_drive_count: i32) -> Result<()> {
    // minParityDrives is 0, so a parity below it cannot occur.
    if set_drive_count > 2 {
        if ss_parity > set_drive_count / 2 {
            return Err(anyhow!("Standard storage class parity {} should be less than or equal to {}", ss_parity, set_drive_count / 2));
        }

        if rrs_parity > set_drive_count / 2 {
            return Err(anyhow!("Reduced redundancy storage class parity {} should be less than or equal to {}", rrs_parity, set_drive_count / 2));
        }
    }

    if ss_parity > 0 && rrs_parity > 0
        && ss_parity < rrs_parity {
            return Err(anyhow!("Standard storage class parity drives {} should be greater than or equal to Reduced redundancy storage class parity drives {}", ss_parity, rrs_parity));
        }
    Ok(())
}

// Enabled returns if storageClass is enabled is enabled.
pub fn enabled(kvs: &config::KVS) -> bool {
    let ssc = kvs.get_value(CLASS_STANDARD);
    let rrsc = kvs.get_value(CLASS_RRS);
    ssc != "" || rrsc != ""
}

// DefaultParityBlocks returns default parity blocks for 'drive' count
pub fn default_parity_blocks(drive: i32) -> i32 {
    match drive {
        1 => 0,
        3 | 2 => 1,
        4 | 5 => 2,
        6 | 7 => 3,
        _ => 4,
    }
}

// LookupConfig - lookup storage class config and override with valid environment settings if any.
pub fn lookup_config(kvs: &config::KVS, set_drive_count: i32) -> Result<Config> {
    let mut cfg = Config::default();

    let deprecated_keys: Vec<&str> = vec![
        "dma",
    ];

    config::check_valid_keys(config::STORAGE_CLASS_SUB_SYS, kvs, &DEFAULT_KVS, &deprecated_keys)?;

    let ssc = env::get_value(STANDARD_ENV, &kvs.get_value(CLASS_STANDARD));
    let rrsc = env::get_value(RRS_ENV, &kvs.get_value(CLASS_RRS));
    // Check for environment variables and parse into storageClass struct
    if ssc != "" {
        cfg.standard = parse_storage_class(&ssc)?;
    } else {
        cfg.standard.parity = default_parity_blocks(set_drive_count);
    }

    if rrsc != "" {
        cfg.rrs = parse_storage_class(&rrsc)?;
    } else {
        cfg.rrs.parity = DEFAULT_RRS_PARITY;
        if set_drive_count == 1 {
            cfg.rrs.parity = 0;
        }
    }

    // Validation is done after parsing both the storage classes. This is needed because we need one
    // storage class value to deduce the correct value of the other storage class.
    validate_both_parities(cfg.standard.parity, cfg.rrs.parity, set_drive_count)?;

    cfg.optimize = env::get_value(OPTIMIZE_ENV, &kvs.get_value(OPTIMIZE));

    cfg.inline_block = lookup_inline_block(kvs)?;

    cfg.initialized = true;

    Ok(cfg)
}

/// The inline block size: the configured value, or the 128KiB default.
fn lookup_inline_block(kvs: &config::KVS) -> Result<i64> {
    let inline_block_str = env::get_value(INLINE_BLOCK_ENV, &kvs.get_value(INLINE_BLOCK));
    if inline_block_str == "" {
        return Ok((128 * KI_BYTE) as i64);
    }
    // TODO(port): humanize.ParseBytes -> bytesize crate (extra crate)
    let inline_block: u64 = inline_block_str.parse::<bytesize::ByteSize>().map_err(|error| anyhow!(error))?.as_u64();
    let signed_block = i64::try_from(inline_block)
        .map_err(|_| anyhow!("inline_block value {inline_block_str:?} exceeds the maximum representable size"))?;
    if inline_block > 128 * KI_BYTE {
        config_log_once_if(anyhow!("inline block value bigger than recommended max of 128KiB -> {}, performance may degrade for PUT please benchmark the changes", inline_block_str), &inline_block_str);
    }
    Ok(signed_block)
}

/// Installs the sink; the first call wins and later calls return false.
pub fn set_log_once_hook(f: LogOnceFn) -> bool {
    LOG_ONCE_HOOK.set(f).is_ok()
}

/// Reports `err` once per `id` through the installed sink; stderr when none is installed.
pub fn config_log_once_if(err: Error, id: &str) {
    report_config_error(LOG_ONCE_HOOK.get(), err, id, &mut print_config_error);
}

fn report_config_error(
    hook: Option<&LogOnceFn>,
    err: Error,
    id: &str,
    print: &mut dyn FnMut(std::fmt::Arguments<'_>),
) {
    match hook {
        Some(sink) => sink(err, id),
        None => print(format_args!("config: {id}: {err}")),
    }
}

fn print_config_error(message: std::fmt::Arguments<'_>) {
    eprintln!("{message}");
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "inline_block_tests.rs"]
mod inline_block_tests;
