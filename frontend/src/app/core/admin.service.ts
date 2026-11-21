import { Injectable, inject } from '@angular/core';
import { SubsystemHelp } from '../admin/config-model';
import { SignedHttp } from './signed-http.service';

const API = '/api/v1';

export interface DriveInfo {
  endpoint: string;
  state: string;
  totalspace: number;
  usedspace: number;
  availspace: number;
  local?: boolean;
  pool_index?: number;
  set_index?: number;
  disk_index?: number;
}

export interface ServerEntry {
  state: string;
  endpoint: string;
  version: string;
  uptime?: number;
  drives?: DriveInfo[];
}

export interface ServerInfo {
  mode: string;
  deploymentID: string;
  region?: string;
  buckets: { count: number };
  objects: { count: number };
  versions: { count: number };
  deletemarkers: { count: number };
  usage: { size: number };
  backend: { backendType: string; onlineDisks?: number; offlineDisks?: number; standardSCParity?: number; rrSCParity?: number; totalSets?: number[]; totalDrivesPerSet?: number[] };
  servers?: ServerEntry[];
}

export interface DataUsage {
  lastUpdate: string;
  objectsCount: number;
  versionsCount: number;
  deleteMarkersCount: number;
  objectsTotalSize: number;
  bucketsCount: number;
  bucketsSizes?: Record<string, number>;
  bucketsUsageInfo?: Record<string, BucketUsage>;
}

export interface BucketUsage {
  size: number;
  objectsCount: number;
  versionsCount?: number;
  /** The number of objects in each range of sizes, under the names the server gives the ranges. */
  objectsSizesHistogram?: Record<string, number>;
}

export interface HealSet {
  id: string;
  pool_index: number;
  set_index: number;
  heal_status: string;
  heal_priority: string;
  total_objects: number;
  disks?: DriveInfo[];
}

/** The answer to starting a check of the data. */
export interface HealStart {
  clientToken: string;
  clientAddress?: string;
  startTime?: string;
}

/** What a poll of a running check returns. */
export interface HealProgress {
  Summary: string;
  FailureDetail?: string;
  StartTime?: string;
  Items?: { Before?: { drives?: { state: string }[] }; After?: { drives?: { state: string }[] } }[] | null;
}

export interface HealStatus {
  offline_nodes?: string[] | null;
  ScannedItemsCount?: number;
  sets?: HealSet[];
  sc_parity?: Record<string, number>;
}

export interface UserInfo {
  status: string;
  policyName?: string;
  memberOf?: string[];
  updatedAt?: string;
}

export interface GroupInfo {
  name: string;
  status: string;
  members?: string[];
  policy?: string;
  updatedAt?: string;
}

export interface ServiceAccount {
  parentUser: string;
  accountStatus: string;
  impliedPolicy: boolean;
  accessKey: string;
  name?: string;
  description?: string;
  expiration?: string;
}

export interface NewCredentials {
  accessKey: string;
  secretKey: string;
  expiration?: string;
}

export interface PoolInfo {
  id: number;
  cmdline: string;
  lastUpdate?: string;
  decommissionInfo?: { startTime: string; totalSize: number; currentSize: number; complete: boolean; failed: boolean; canceled: boolean; objectsDecommissioned: number };
}

/** The place and the settings of one backend of a tier. */
export interface TierBackend {
  Endpoint?: string;
  AccessKey?: string;
  SecretKey?: string;
  AccountName?: string;
  AccountKey?: string;
  Creds?: string;
  Bucket?: string;
  Prefix?: string;
  Region?: string;
  StorageClass?: string;
}

/** A tier as the server lists it and takes it: the settings are under the key of the type. */
export interface TierConfig {
  Version: string;
  Type: string;
  Name: string;
  S3?: TierBackend;
  Azure?: TierBackend;
  GCS?: TierBackend;
}

export type TierKind = 's3' | 'azure' | 'gcs';

/** What the form of a new tier holds. */
export interface TierForm {
  kind: TierKind;
  name: string;
  endpoint: string;
  accessKey: string;
  secretKey: string;
  accountName: string;
  accountKey: string;
  /** The text of the credentials file of the cloud storage. */
  credentials: string;
  bucket: string;
  prefix: string;
  region: string;
  storageClass: string;
}

function base64Utf8(text: string): string {
  return btoa(Array.from(new TextEncoder().encode(text), (byte) => String.fromCharCode(byte)).join(''));
}

/** The tier a form describes; what the form leaves empty is left out. */
export function tierConfig(form: TierForm): TierConfig {
  const common = { Bucket: form.bucket.trim(), Prefix: form.prefix.trim(), Region: form.region.trim(), StorageClass: form.storageClass.trim(), Endpoint: form.endpoint.trim() };
  const specific: Record<TierKind, TierBackend> = {
    s3: { AccessKey: form.accessKey.trim(), SecretKey: form.secretKey },
    azure: { AccountName: form.accountName.trim(), AccountKey: form.accountKey },
    gcs: { Creds: form.credentials.trim() ? base64Utf8(form.credentials.trim()) : '' },
  };
  const backend = Object.fromEntries(Object.entries({ ...common, ...specific[form.kind] }).filter(([, value]) => value !== '')) as TierBackend;
  const key = { s3: 'S3', azure: 'Azure', gcs: 'GCS' }[form.kind] as 'S3' | 'Azure' | 'GCS';
  return { Version: 'v1', Type: form.kind, Name: form.name.trim(), [key]: { Name: form.name.trim(), ...backend } };
}

export interface ConfigHistoryEntry {
  restoreId: string;
  createTime: string;
  data: string;
}

export interface ConfigLine {
  subsystem: string;
  /** The name of a subsystem that has several, such as `notify_webhook:primary`; empty otherwise. */
  target: string;
  /** What the line says, `key=value` in the order of the line. */
  pairs: { key: string; value: string }[];
  /** The line as it is sent back to change it. */
  text: string;
  /** The line is a comment: the subsystem is at its defaults. */
  commented: boolean;
}

/** Reads the configuration the server prints: one line for each subsystem, `subsystem[:target] key=value ...`. */
export function parseConfig(text: string): ConfigLine[] {
  const lines: ConfigLine[] = [];
  for (const raw of text.split('\n')) {
    const line = raw.trim();
    if (!line) {
      continue;
    }
    const commented = line.startsWith('#');
    const body = commented ? line.slice(1).trim() : line;
    const space = body.search(/\s/);
    const head = space < 0 ? body : body.slice(0, space);
    const rest = space < 0 ? '' : body.slice(space + 1);
    const [subsystem, target = ''] = head.split(':', 2);
    const pairs = [...rest.matchAll(/([A-Za-z0-9_.-]+)=("[^"]*"|\S*)/g)].map((match) => ({ key: match[1], value: match[2].replace(/^"|"$/g, '') }));
    lines.push({ subsystem, target, pairs, text: body, commented });
  }
  return lines;
}

/** The admin REST API under `/api/v1`. */
@Injectable({ providedIn: 'root' })
export class AdminService {
  private readonly http = inject(SignedHttp);

  info(): Promise<ServerInfo> {
    return this.http.json('GET', `${API}/info`);
  }

  usage(): Promise<DataUsage> {
    return this.http.json('GET', `${API}/usage`);
  }

  /** The size limit of a bucket in bytes; 0 for none. */
  async bucketQuota(bucket: string): Promise<number> {
    const answer = await this.http.json<{ quota?: number; size?: number }>('GET', `${API}/buckets/${encodeURIComponent(bucket)}/quota`);
    return answer?.size || answer?.quota || 0;
  }

  /** Sets the size limit of a bucket in bytes; 0 removes it. */
  setBucketQuota(bucket: string, bytes: number): Promise<void> {
    return this.http.json('PUT', `${API}/buckets/${encodeURIComponent(bucket)}/quota`, { body: { quota: bytes, size: bytes, quotatype: 'hard' } });
  }

  /** Starts a check of all the data that repairs what it finds. */
  startHeal(deep: boolean): Promise<HealStart> {
    return this.http.json('POST', `${API}/heal`, { query: { forceStart: true }, body: { recursive: true, dryRun: false, scanMode: deep ? 2 : 1 } });
  }

  /** The items a running check has handled since the last poll, and whether it is still running. */
  healProgress(clientToken: string): Promise<HealProgress> {
    return this.http.json('POST', `${API}/heal`, { query: { clientToken } });
  }

  stopHeal(): Promise<void> {
    return this.http.json('POST', `${API}/heal`, { query: { forceStop: true } });
  }

  healStatus(): Promise<HealStatus> {
    return this.http.json('GET', `${API}/heal-status`);
  }

  users(): Promise<Record<string, UserInfo>> {
    return this.http.json('GET', `${API}/users`);
  }

  /** Adds a user, or sets a new password for one that exists (the status is kept as given). */
  addUser(accessKey: string, secretKey: string, enabled = true): Promise<void> {
    return this.http.json('PUT', `${API}/users/${accessKey}`, { body: { secretKey, status: enabled ? 'enabled' : 'disabled' } });
  }

  removeUser(accessKey: string): Promise<void> {
    return this.http.json('DELETE', `${API}/users/${accessKey}`);
  }

  setUserStatus(accessKey: string, enabled: boolean): Promise<void> {
    return this.http.json('PUT', `${API}/users/${accessKey}/status`, { query: { status: enabled ? 'enabled' : 'disabled' } });
  }

  /** Attaches a policy to a user or a group; an empty name detaches what was attached. */
  mapPolicy(policyName: string, userOrGroup: string, isGroup: boolean): Promise<void> {
    return this.http.json('PUT', `${API}/policy-mappings`, { query: { policyName, userOrGroup, isGroup } });
  }

  groups(): Promise<string[]> {
    return this.http.json('GET', `${API}/groups`);
  }

  group(name: string): Promise<GroupInfo> {
    return this.http.json('GET', `${API}/groups/${name}`);
  }

  updateGroupMembers(group: string, members: string[], isRemove: boolean): Promise<void> {
    return this.http.json('PUT', `${API}/groups/${group}/members`, { body: { group, members, isRemove } });
  }

  setGroupStatus(group: string, enabled: boolean): Promise<void> {
    return this.http.json('PUT', `${API}/groups/${group}/status`, { query: { status: enabled ? 'enabled' : 'disabled' } });
  }

  policies(): Promise<Record<string, unknown>> {
    return this.http.json('GET', `${API}/policies`);
  }

  putPolicy(name: string, document: unknown): Promise<void> {
    return this.http.json('PUT', `${API}/policies/${name}`, { body: document });
  }

  removePolicy(name: string): Promise<void> {
    return this.http.json('DELETE', `${API}/policies/${name}`);
  }

  async serviceAccounts(user: string): Promise<ServiceAccount[]> {
    const answer = await this.http.json<{ accounts: ServiceAccount[] | null }>('GET', `${API}/service-accounts`, { query: { user: user || undefined } });
    return answer?.accounts ?? [];
  }

  async addServiceAccount(targetUser: string, name: string, description: string, expiration?: Date): Promise<NewCredentials> {
    const answer = await this.http.json<{ credentials: NewCredentials }>('PUT', `${API}/service-accounts`, { body: { targetUser, name: name || undefined, description: description || undefined, expiration: expiration?.toISOString() } });
    return answer.credentials;
  }

  removeServiceAccount(accessKey: string): Promise<void> {
    return this.http.json('DELETE', `${API}/service-accounts/${accessKey}`);
  }

  pools(): Promise<PoolInfo[]> {
    return this.http.json('GET', `${API}/pools`);
  }

  startDecommission(pool: number | string): Promise<void> {
    return this.http.json('POST', `${API}/pools/${pool}/decommission`);
  }

  cancelDecommission(pool: number | string): Promise<void> {
    return this.http.json('DELETE', `${API}/pools/${pool}/decommission`);
  }

  tiers(): Promise<TierConfig[]> {
    return this.http.json('GET', `${API}/tiers`);
  }

  addTier(config: TierConfig): Promise<void> {
    return this.http.json('PUT', `${API}/tiers`, { body: config });
  }

  /** Asks the server to reach the backend of a tier with its settings. */
  verifyTier(name: string): Promise<void> {
    return this.http.json('GET', `${API}/tiers/${name}/verify`);
  }

  removeTier(name: string): Promise<void> {
    return this.http.json('DELETE', `${API}/tiers/${name}`);
  }

  async config(): Promise<ConfigLine[]> {
    const response = await this.http.send('GET', `${API}/config`);
    return parseConfig(await response.text());
  }

  /** Sets the keys of a subsystem: the text is the line `subsystem key=value ...`. Tells whether the server must restart. */
  async setConfig(line: string): Promise<boolean> {
    const response = await this.http.send('PUT', `${API}/config/kv`, { body: line });
    const text = await response.text();
    return text ? (JSON.parse(text) as { restart: boolean }).restart : false;
  }

  /** What the server says about the settings of a subsystem. */
  configHelp(subsystem: string): Promise<SubsystemHelp> {
    return this.http.json('GET', `${API}/config/help`, { query: { key: '', subSys: subsystem } });
  }

  /** Puts a subsystem (or one target of it, `notify_webhook:primary`) back to its defaults; a target is removed. */
  async resetConfig(subsystem: string): Promise<boolean> {
    const response = await this.http.send('DELETE', `${API}/config/kv`, { body: subsystem });
    const text = await response.text();
    return text ? (JSON.parse(text) as { restart: boolean }).restart : false;
  }

  configHistory(): Promise<ConfigHistoryEntry[]> {
    return this.http.json('GET', `${API}/config/history`);
  }

  restoreConfig(restoreId: string): Promise<void> {
    return this.http.json('PUT', `${API}/config/history/${restoreId}`);
  }
}
