use s3lite_kernel::domain::kernel::vendor_ident::Ident;
pub static TIER_CFG_REFRESH_AT_HDR: Ident = Ident::header_canonical("TierCfg-RefreshedAt");

/// What the name of the client of a remote tier starts with (the user agent, the STS session): `{vendor}-tier-`.
pub static TIER_CLIENT_PREFIX: Ident = Ident::name("-tier-");
