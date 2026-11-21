// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Group } from '../../api/models/group';
import { Policy } from '../../api/models/policy';
import { ServiceAccount } from '../../api/models/service-account';
import { ServiceAccountCreds } from '../../api/models/service-account-creds';
import { ServiceAccounts } from '../../api/models/service-accounts';
import { User } from '../../api/models/user';
import { ApiError } from '../signing/signed-http';
import {
  CreatedCredentials,
  GroupRecord,
  ServiceAccountChange,
  ServiceAccountCreation,
  ServiceAccountEntry,
  ServiceAccountRecord,
  UserRecord,
} from './identity-records';

/** The names in a list the server writes as one text separated by commas; blank means none. */
export function splitNames(text: string | undefined): string[] {
  return (text ?? '')
    .split(',')
    .map((name) => name.trim())
    .filter((name) => name !== '');
}

/** One user as the console shows it. */
export function userOf(accessKey: string, record: UserRecord): User {
  const policy = splitNames(record.policyName);
  return { accessKey, memberOf: record.memberOf ?? [], policy, status: record.status ?? 'enabled', hasPolicy: policy.length > 0 };
}

/** One group as the console shows it. */
export function groupOf(name: string, record: GroupRecord): Group {
  return { name, members: record.members ?? [], policy: record.policy ?? '', status: record.status ?? 'enabled' };
}

/** A policy document as the console shows it: JSON text. */
export function policyOf(name: string, document: unknown): Policy {
  return { name, policy: typeof document === 'string' ? document : JSON.stringify(document) };
}

/** The server writes "no expiry" as nothing or as the Unix epoch; the console wants nothing. */
export function expirationOf(value: string | null | undefined): string | undefined {
  return value && new Date(value).getTime() > 0 ? value : undefined;
}

/** One row of the list of access keys. */
export function serviceAccountRowOf(entry: ServiceAccountEntry): ServiceAccounts[number] {
  return {
    accessKey: entry.accessKey,
    name: entry.name,
    description: entry.description,
    accountStatus: entry.accountStatus,
    expiration: expirationOf(entry.expiration),
  };
}

/** Does the policy text say nothing at all (no statements)? The server writes that for the key of the root user, which inherits everything. */
function isEmptyPolicy(text: string | undefined): boolean {
  try {
    const { Statement } = JSON.parse(text ?? '') as { Statement?: unknown[] | null };
    return !Statement || Statement.length === 0;
  } catch {
    return false;
  }
}

/** The details of one access key. */
export function serviceAccountOf(record: ServiceAccountRecord): ServiceAccount {
  return {
    parentUser: record.parentUser,
    accountStatus: record.accountStatus,
    impliedPolicy: record.impliedPolicy,
    policy: isEmptyPolicy(record.policy) ? '' : record.policy,
    name: record.name,
    description: record.description,
    expiration: expirationOf(record.expiration),
  };
}

/** The keys a new access key got. */
export function credentialsOf(created: CreatedCredentials): ServiceAccountCreds {
  return { accessKey: created.accessKey, secretKey: created.secretKey };
}

/** The text of a policy document as an object, for a request body; a blank text is no policy. */
export function documentOf(policy: string | undefined): unknown {
  if (!policy?.trim()) {
    return undefined;
  }
  try {
    return JSON.parse(policy);
  } catch {
    throw new ApiError(400, 'The policy is not valid JSON');
  }
}

/** The moment the server reads as "never expires". */
export const NEVER_EXPIRES = '1970-01-01T00:00:00Z';

/** The fields the console sends when it makes an access key (with or without keys of its own). */
export interface AccessKeyForm {
  accessKey?: string;
  secretKey?: string;
  name?: string;
  description?: string;
  comment?: string;
  expiry?: string;
  policy?: string;
}

/** What the server wants to make an access key of `targetUser` (the caller when none is named). */
export function serviceAccountCreationOf(form: AccessKeyForm, targetUser?: string): ServiceAccountCreation {
  return {
    targetUser,
    accessKey: form.accessKey || undefined,
    secretKey: form.secretKey || undefined,
    name: form.name || undefined,
    description: form.description || form.comment || undefined,
    expiration: form.expiry || undefined,
    policy: documentOf(form.policy),
  };
}

/** The fields the console sends when it saves an access key. */
export interface AccessKeyChanges extends AccessKeyForm {
  status?: string;
}

function sameDocument(left: string | undefined, right: string | undefined): boolean {
  try {
    return JSON.stringify(JSON.parse(left ?? '')) === JSON.stringify(JSON.parse(right ?? ''));
  } catch {
    return false;
  }
}

/**
 * What to tell the server so that the access key becomes what the form says. A key that inherits the policy of its user and
 * is saved with the policy it showed keeps inheriting; no expiry in the form means the key never expires.
 */
export function serviceAccountChangeOf(form: AccessKeyChanges, current: ServiceAccountRecord): ServiceAccountChange {
  const keepsInheriting = current.impliedPolicy === true && sameDocument(form.policy, current.policy);
  return {
    newPolicy: keepsInheriting ? undefined : documentOf(form.policy),
    newSecretKey: form.secretKey || undefined,
    newStatus: form.status || undefined,
    newName: form.name || undefined,
    newDescription: form.description || undefined,
    newExpiration: form.expiry || NEVER_EXPIRES,
  };
}
