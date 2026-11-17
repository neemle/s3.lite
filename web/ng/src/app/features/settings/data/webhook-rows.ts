import { Configuration } from '../../../api/models/configuration';
import { ConfigurationKv } from '../../../api/models/configuration-kv';

/** One webhook target as shown in the endpoint table. */
export interface EndpointRow {
  readonly name: string;
  readonly endpoint: string;
  readonly enabled: boolean;
  /** At least one value is fixed by an environment variable: view only, cannot be deleted. */
  readonly fromEnv: boolean;
  /** The unnamed target (`logger_webhook` itself); it is reset, not deleted. */
  readonly isDefault: boolean;
  readonly config: Configuration;
}

function kv(config: Configuration, key: string): ConfigurationKv | undefined {
  return (config.key_values ?? []).find((item) => item.key === key);
}

function shownValue(item: ConfigurationKv | undefined): string {
  return item?.env_override
    ? (item.env_override.value ?? '')
    : (item?.value ?? '');
}

/** Targets are enabled unless `enable` is set to something other than "on". */
function isEnabled(config: Configuration): boolean {
  const value = shownValue(kv(config, 'enable'));
  return value === '' || value === 'on';
}

export function toEndpointRow(config: Configuration): EndpointRow {
  const name = config.name ?? '';
  return {
    name,
    endpoint: shownValue(kv(config, 'endpoint')),
    enabled: isEnabled(config),
    fromEnv: (config.key_values ?? []).some((item) => !!item.env_override),
    isDefault: !name.includes(':'),
    config,
  };
}

/** Value of a key for editing: the environment value when overridden, else the stored one. */
export function configValue(config: Configuration | null, key: string): string {
  return config ? shownValue(kv(config, key)) : '';
}
