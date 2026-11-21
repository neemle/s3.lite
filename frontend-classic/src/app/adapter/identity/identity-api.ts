// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Injectable, inject } from '@angular/core';
import { SignedHttp } from '../signing/signed-http';
import {
  CreatedCredentials,
  GroupRecord,
  PolicyEntities,
  ServiceAccountChange,
  ServiceAccountCreation,
  ServiceAccountEntry,
  ServiceAccountRecord,
  UserRecord,
} from './identity-records';

const ROOT = '/api/v1';

function segment(name: string): string {
  return encodeURIComponent(name);
}

/** The identity calls of the admin REST API (`/api/v1`): users, groups, policies, who has which policy, service accounts. */
@Injectable({ providedIn: 'root' })
export class IdentityApi {
  private readonly http = inject(SignedHttp);

  /** Every user with its record. With a bucket: the users that have access to it. */
  async users(bucket?: string): Promise<Record<string, UserRecord>> {
    return (await this.http.json<Record<string, UserRecord> | null>('GET', `${ROOT}/users`, { query: { bucket } })) ?? {};
  }

  user(accessKey: string): Promise<UserRecord> {
    return this.http.json<UserRecord>('GET', `${ROOT}/users/${segment(accessKey)}`);
  }

  async putUser(accessKey: string, secretKey: string, status: string): Promise<void> {
    await this.http.json('PUT', `${ROOT}/users/${segment(accessKey)}`, { body: { secretKey, status } });
  }

  async removeUser(accessKey: string): Promise<void> {
    await this.http.json('DELETE', `${ROOT}/users/${segment(accessKey)}`);
  }

  async setUserStatus(accessKey: string, status: string): Promise<void> {
    await this.http.json('PUT', `${ROOT}/users/${segment(accessKey)}/status`, { query: { status } });
  }

  async groups(): Promise<string[]> {
    return (await this.http.json<string[] | null>('GET', `${ROOT}/groups`)) ?? [];
  }

  group(name: string): Promise<GroupRecord> {
    return this.http.json<GroupRecord>('GET', `${ROOT}/groups/${segment(name)}`);
  }

  /** Adds the members to the group (which makes the group when it is new) or takes them out; no members and `remove` deletes an empty group. */
  async changeMembers(group: string, members: readonly string[], remove: boolean): Promise<void> {
    await this.http.json('PUT', `${ROOT}/groups/${segment(group)}/members`, { body: { members, isRemove: remove } });
  }

  async setGroupStatus(group: string, status: string): Promise<void> {
    await this.http.json('PUT', `${ROOT}/groups/${segment(group)}/status`, { query: { status } });
  }

  /** The policies by name with their documents. With a bucket: the policies that give access to it. */
  async policies(bucket?: string): Promise<Record<string, unknown>> {
    return (await this.http.json<Record<string, unknown> | null>('GET', `${ROOT}/policies`, { query: { bucket } })) ?? {};
  }

  /** The document of a policy. */
  policy(name: string): Promise<unknown> {
    return this.http.json<unknown>('GET', `${ROOT}/policies/${segment(name)}`);
  }

  async putPolicy(name: string, document: unknown): Promise<void> {
    await this.http.json('PUT', `${ROOT}/policies/${segment(name)}`, { body: document });
  }

  async removePolicy(name: string): Promise<void> {
    await this.http.json('DELETE', `${ROOT}/policies/${segment(name)}`);
  }

  /** Sets the policies of a user or a group to exactly these; none clears them. */
  async setPolicies(entity: string, isGroup: boolean, policies: readonly string[]): Promise<void> {
    await this.http.json('PUT', `${ROOT}/policy-mappings`, { query: { policyName: policies.join(','), userOrGroup: entity, isGroup } });
  }

  /** Who has the policy, or which policies the users and groups have. */
  policyEntities(query: { policy?: string; user?: string; group?: string }): Promise<PolicyEntities> {
    return this.http.json<PolicyEntities>('GET', `${ROOT}/policy-mappings`, { query });
  }

  /** The service accounts of a user, or of the caller when none is named. */
  async serviceAccounts(user?: string): Promise<ServiceAccountEntry[]> {
    const reply = await this.http.json<{ accounts?: ServiceAccountEntry[] | null }>('GET', `${ROOT}/service-accounts`, { query: { user } });
    return reply?.accounts ?? [];
  }

  serviceAccount(accessKey: string): Promise<ServiceAccountRecord> {
    return this.http.json<ServiceAccountRecord>('GET', `${ROOT}/service-accounts/${segment(accessKey)}`);
  }

  async addServiceAccount(request: ServiceAccountCreation): Promise<CreatedCredentials> {
    const reply = await this.http.json<{ credentials: CreatedCredentials }>('PUT', `${ROOT}/service-accounts`, { body: request });
    return reply.credentials;
  }

  async changeServiceAccount(accessKey: string, change: ServiceAccountChange): Promise<void> {
    await this.http.json('POST', `${ROOT}/service-accounts/${segment(accessKey)}`, { body: change });
  }

  async removeServiceAccount(accessKey: string): Promise<void> {
    await this.http.json('DELETE', `${ROOT}/service-accounts/${segment(accessKey)}`);
  }
}
