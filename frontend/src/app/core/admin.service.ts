import { Injectable, inject } from '@angular/core';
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

  users(): Promise<Record<string, UserInfo>> {
    return this.http.json('GET', `${API}/users`);
  }

  addUser(accessKey: string, secretKey: string): Promise<void> {
    return this.http.json('PUT', `${API}/users/${accessKey}`, { body: { secretKey, status: 'enabled' } });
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

  async addServiceAccount(targetUser: string, name: string, description: string): Promise<NewCredentials> {
    const answer = await this.http.json<{ credentials: NewCredentials }>('PUT', `${API}/service-accounts`, { body: { targetUser, name: name || undefined, description: description || undefined } });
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

  tiers(): Promise<{ name: string; type?: string; [key: string]: unknown }[]> {
    return this.http.json('GET', `${API}/tiers`);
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

  configHistory(): Promise<ConfigHistoryEntry[]> {
    return this.http.json('GET', `${API}/config/history`);
  }

  restoreConfig(restoreId: string): Promise<void> {
    return this.http.json('PUT', `${API}/config/history/${restoreId}`);
  }
}
