import { IdpServerConfigurationInfo } from '../../../api/models/idp-server-configuration-info';
import { isDefaultIdp } from '../idp-paths';
import { IdpValues } from './idp-fields';

export interface ParsedIdp {
  readonly values: IdpValues;
  /** Key to the environment variable that sets it. */
  readonly overrides: IdpValues;
  readonly enabled: boolean;
}

/** Environment variable that would set an OpenID key of the named configuration. */
export function openIdEnvName(key: string, name: string): string {
  const suffix = isDefaultIdp(name) ? '' : `_${name}`;
  return `S3LITE_IDENTITY_OPENID_${key.toUpperCase()}${suffix}`;
}

export function parseIdpInfo(
  info: readonly IdpServerConfigurationInfo[],
  name: string,
): ParsedIdp {
  const values: Record<string, string> = {};
  const overrides: Record<string, string> = {};
  let enabled = false;
  for (const item of info) {
    if (!item.key) {
      continue;
    }
    values[item.key] = item.value ?? '';
    if (item.key === 'enable') {
      enabled = item.value === 'on';
    }
    if (item.isEnv) {
      overrides[item.key] = openIdEnvName(item.key, name);
    }
  }
  return { values, overrides, enabled };
}
