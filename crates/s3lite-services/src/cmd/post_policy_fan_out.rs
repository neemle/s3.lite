//! PORT OF go-src/cmd/post-policy-fan-out.go (128 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::s3_client as s3c;
use crate::s3_client::pkg::tags;
use crate::internal::crypto;
use crate::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::kms;

#[derive(Default, Clone)]
pub struct fanOutOptions {
    pub Kind: Option<&'static dyn crypto::Type>,
    pub KeyID: String,
    pub Key: Vec<u8>,
    pub KmsCtx: kms::Context,
    pub Checksum: Option<hash::Checksum>,
    pub MD5Hex: String,
}

// fanOutPutObject takes an input source reader and fans out multiple PUT operations
// based on the incoming fan-out request, a context cancellation by the caller
// would ensure all fan-out operations are canceled.
pub async fn fanOutPutObject(ctx: &Ctx, bucket: &str, objectAPI: Arc<dyn ObjectLayer>, fanOutEntries: &[s3c::PutObjectFanOutEntry], fanOutBuf: &[u8], opts: &fanOutOptions) -> (Vec<ObjectInfo>, Vec<Option<Error>>) {
    let mut errs: Vec<Option<Error>> = (0..fanOutEntries.len()).map(|_| None).collect();
    let mut objInfos: Vec<ObjectInfo> = vec![ObjectInfo::default(); fanOutEntries.len()];

    // wg.Add(1); go func(idx int, req ...) { defer wg.Done() ... }(i, req)
    let mut wg = Vec::with_capacity(fanOutEntries.len());
    for (i, req) in fanOutEntries.iter().enumerate() {
        let objectAPI = objectAPI.clone();
        wg.push(async move {
            let idx = i;
            let mut errI: Option<Error> = None;
            let mut objInfoI = ObjectInfo { Name: req.Key.clone(), ..Default::default() };

            'body: {
                let hopts = hash::Options {
                    Size: fanOutBuf.len() as i64,
                    MD5Hex: opts.MD5Hex.clone(),
                    SHA256Hex: String::new(),
                    ActualSize: -1,
                    DisableMD5: true,
                    ..Default::default()
                };
                let hr = hash::NewReaderWithOpts(&s3lite_ctx::Ctx::from(ctx.to_token().clone()), Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(fanOutBuf.to_vec())))), hopts);
                let mut hr = match hr {
                    Err(err) => {
                        errI = Some(err);
                        break 'body;
                    }
                    Ok(hr) => Arc::new(hr),
                };

                let mut reader = NewPutObjReader(hr.clone());
                // defer func() { reader.Close(); hr.Close() }()  -- see after the labeled block

                let mut userDefined: HashMap<String, String> = HashMap::with_capacity(req.UserMetadata.len());
                // maps.Copy(userDefined, req.UserMetadata)
                for (k, v) in req.UserMetadata.iter() {
                    userDefined.insert(k.clone(), v.clone());
                }

                let tgs = tags::NewTags(&req.UserTags, true);
                let tgs = match tgs {
                    Err(err) => {
                        errI = Some(err);
                        break 'body;
                    }
                    Ok(t) => t,
                };

                userDefined.insert(xhttp::AmzObjectTagging.to_string(), tgs.String());

                if opts.Kind.is_some() {
                    let r = newEncryptReader(&ctx.to_token(), Box::new(hash::ArcReaderIo(hr.clone())), opts.Kind, &opts.KeyID, &opts.Key, bucket, &req.Key, &mut userDefined, opts.KmsCtx.clone()).await;
                    let (encrd, objectEncryptionKey) = match r {
                        Err(err) => {
                            errI = Some(err);
                            break 'body;
                        }
                        Ok(r) => r,
                    };

                    // do not try to verify encrypted content/
                    let nhr = hash::NewReader(&s3lite_ctx::Ctx::from(ctx.to_token().clone()), Box::new(hash::PlainReader(encrd)), -1, "", "", -1);
                    hr = match nhr {
                        Err(err) => {
                            errI = Some(err);
                            break 'body;
                        }
                        Ok(h) => Arc::new(h),
                    };

                    if let Err(err) = reader.WithEncryption(hr.clone(), &objectEncryptionKey) {
                        errI = Some(err);
                        break 'body;
                    }
                }

                let objInfo = ObjectLayer::PutObject(&*objectAPI, ctx, ObjectRef::new(bucket, &req.Key), reader, ObjectOptions {
                    Versioned: app().buckets.bucket_versioning_sys.PrefixEnabled(bucket, &req.Key).await,
                    VersionSuspended: app().buckets.bucket_versioning_sys.PrefixSuspended(bucket, &req.Key).await,
                    UserDefined: userDefined,
                    ..Default::default()
                }).await;
                match objInfo {
                    Err(err) => {
                        errI = Some(err);
                        break 'body;
                    }
                    Ok(objInfo) => {
                        objInfoI = objInfo;
                    }
                }

                // deferred closers (run in LIFO order at function exit)
                // reader (PutObjReader) was moved into PutObject; hash::Reader::Close is a no-op.
                if let Some(h) = Arc::get_mut(&mut hr) {
                    if let Err(err) = h.Close() {
                        errI = Some(err);
                    }
                }
            }
            (idx, objInfoI, errI)
        });
    }
    // wg.Wait()
    for (idx, objInfo, err) in futures::future::join_all(wg).await {
        objInfos[idx] = objInfo;
        errs[idx] = err;
    }

    (objInfos, errs)
}
