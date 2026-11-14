//! PORT OF go-src/internal/config/lambda/parse.go (219 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context::Context;

use once_cell::sync::Lazy;
use tokio_util::sync::CancellationToken;

use crate::internal::config;
use crate::internal::config::lambda::event;
use crate::internal::config::lambda::target;
use crate::internal::config::{KV, KVS};
use crate::internal::logger;
// TODO(port): silo-pkg crate mapping (env / net) assumed at crate::pkg
use crate::pkg::env;
use crate::pkg::net as xnet;

pub const logSubsys: &str = "notify";

pub fn logOnceIf(ctx: &Context, err: Option<&Error>, id: &str, errKind: &[&str]) {
    logger::LogOnceIf(ctx, logSubsys, err, id, errKind);
}

// ErrTargetsOffline - Indicates single/multiple target failures.
pub fn ErrTargetsOffline() -> Error {
    anyhow!("one or more targets are offline. Please use `mc admin info --json` to check the offline targets")
}

// TestSubSysLambdaTargets - tests notification targets of given subsystem
pub async fn TestSubSysLambdaTargets(
    ctx: &CancellationToken,
    cfg: &config::Config,
    subSys: &str,
    transport: Option<reqwest::Client>,
) -> Result<()> {
    checkValidLambdaKeysForSubSys(subSys, cfg.sub(subSys))?;

    let targetList = fetchSubSysTargets(ctx, cfg, subSys, transport).await?;

    // for _, target := range targetList { defer target.Close() }
    let res = async {
        for target in targetList.iter() {
            let r = target.IsActive().await;
            let mut err: Option<Error> = None;
            match r {
                Ok(yes) => {
                    if !yes {
                        err = Some(ErrTargetsOffline());
                    }
                }
                Err(e) => err = Some(e),
            }
            if let Some(err) = err {
                return Err(anyhow!("error ({}): {}", target.ID(), err));
            }
        }
        Ok(())
    }
    .await;

    for target in targetList.iter() {
        let _ = target.Close().await;
    }

    res
}

pub async fn fetchSubSysTargets(
    ctx: &CancellationToken,
    cfg: &config::Config,
    subSys: &str,
    transport: Option<reqwest::Client>,
) -> Result<Vec<Arc<dyn event::Target>>> {
    let mut targets: Vec<Arc<dyn event::Target>> = Vec::new();
    checkValidLambdaKeysForSubSys(subSys, cfg.sub(subSys))?;

    if subSys == config::LambdaWebhookSubSys {
        let webhookTargets = GetLambdaWebhook(cfg.sub(config::LambdaWebhookSubSys), transport.clone())?;
        for (id, args) in webhookTargets.into_iter() {
            if !args.Enable {
                continue;
            }
            let t = target::NewWebhookTarget(ctx, &id, args, Arc::new(logOnceIf), transport.clone())?;
            targets.push(Arc::new(t));
        }
    }
    Ok(targets)
}

// FetchEnabledTargets - Returns a set of configured TargetList
pub async fn FetchEnabledTargets(
    ctx: &CancellationToken,
    cfg: &config::Config,
    transport: Option<reqwest::Client>,
) -> Result<event::TargetList> {
    let targetList = event::NewTargetList();
    for subSys in config::LambdaSubSystems.ToSlice() {
        let targets = fetchSubSysTargets(ctx, cfg, &subSys, transport.clone()).await?;
        for t in targets {
            targetList.Add(vec![t])?;
        }
    }
    Ok(targetList)
}

// DefaultLambdaKVS - default notification list of kvs.
pub static DefaultLambdaKVS: Lazy<HashMap<String, KVS>> = Lazy::new(|| {
    let mut m = HashMap::new();
    m.insert(config::LambdaWebhookSubSys.to_string(), DefaultWebhookKVS.clone());
    m
});

// DefaultWebhookKVS - default KV for webhook config
pub static DefaultWebhookKVS: Lazy<KVS> = Lazy::new(|| {
    KVS(vec![
        KV {
            Key: config::Enable.to_string(),
            Value: config::EnableOff.to_string(),
            ..Default::default()
        },
        KV {
            Key: target::WebhookEndpoint.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
        KV {
            Key: target::WebhookAuthToken.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
        KV {
            Key: target::WebhookClientCert.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
        KV {
            Key: target::WebhookClientKey.to_string(),
            Value: "".to_string(),
            ..Default::default()
        },
    ])
});

pub fn checkValidLambdaKeysForSubSys(subSys: &str, tgt: &HashMap<String, KVS>) -> Result<()> {
    let validKVS = match DefaultLambdaKVS.get(subSys) {
        Some(v) => v,
        None => return Ok(()),
    };
    for (tname, kv) in tgt.iter() {
        let mut subSysTarget = subSys.to_string();
        if tname != config::Default {
            subSysTarget = subSys.to_string() + config::SubSystemSeparator + tname;
        }
        let (v, ok) = kv.Lookup(config::Enable);
        if ok {
            if v == config::EnableOn {
                config::CheckValidKeys(&subSysTarget, kv, validKVS, &[])?;
            }
        }
    }
    Ok(())
}

// GetLambdaWebhook - returns a map of registered notification 'webhook' targets
pub fn GetLambdaWebhook(
    webhookKVS: &HashMap<String, KVS>,
    transport: Option<reqwest::Client>,
) -> Result<HashMap<String, target::WebhookArgs>> {
    let mut webhookTargets: HashMap<String, target::WebhookArgs> = HashMap::new();
    for (k, kv) in config::Merge(webhookKVS, target::EnvWebhookEnable, &DefaultWebhookKVS) {
        let mut enableEnv = target::EnvWebhookEnable.to_string();
        if k != config::Default {
            enableEnv = enableEnv + config::Default + &k;
        }
        let enabled = config::ParseBool(&env::Get(&enableEnv, &kv.Get(config::Enable)))?;
        if !enabled {
            continue;
        }
        let mut urlEnv = target::EnvWebhookEndpoint.to_string();
        if k != config::Default {
            urlEnv = urlEnv + config::Default + &k;
        }
        let url = xnet::ParseHTTPURL(&env::Get(&urlEnv, &kv.Get(target::WebhookEndpoint)))?;
        let mut authEnv = target::EnvWebhookAuthToken.to_string();
        if k != config::Default {
            authEnv = authEnv + config::Default + &k;
        }
        let mut clientCertEnv = target::EnvWebhookClientCert.to_string();
        if k != config::Default {
            clientCertEnv = clientCertEnv + config::Default + &k;
        }

        let mut clientKeyEnv = target::EnvWebhookClientKey.to_string();
        if k != config::Default {
            clientKeyEnv = clientKeyEnv + config::Default + &k;
        }

        let webhookArgs = target::WebhookArgs {
            Enable: enabled,
            Endpoint: url,
            Transport: transport.clone(),
            AuthToken: env::Get(&authEnv, &kv.Get(target::WebhookAuthToken)),
            ClientCert: env::Get(&clientCertEnv, &kv.Get(target::WebhookClientCert)),
            ClientKey: env::Get(&clientKeyEnv, &kv.Get(target::WebhookClientKey)),
        };
        webhookArgs.Validate()?;
        webhookTargets.insert(k, webhookArgs);
    }
    Ok(webhookTargets)
}
