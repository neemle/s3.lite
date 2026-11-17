/** Identity-provider type segment used by the `/idp/{type}` API. */
export const OPENID_TYPE = 'openid';

/** Name the server gives the unnamed (default) configuration. */
export const DEFAULT_IDP_ID = '_';

/** Absolute URL of the OpenID configuration list (the menu leaf mounting IDP_ROUTES). */
export const OPENID_BASE = '/identity/idp/openid/configurations';

/** Segment of the "create configuration" screen below the list. */
export const ADD_SEGMENT = 'add-idp';

export function isDefaultIdp(name: string): boolean {
  return name === DEFAULT_IDP_ID;
}

export function idpDisplayName(name: string | undefined): string {
  const value = name ?? '';
  return isDefaultIdp(value) ? 'Default' : value;
}

export function idpDetailsUrl(name: string): string[] {
  return [OPENID_BASE, name];
}
