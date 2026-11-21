// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.

/** The answers and requests of the identity part of `/api/v1`, as the server speaks them (recorded from a live server). */

/** `GET /users/{accessKey}` and one entry of `GET /users`. */
export interface UserRecord {
  policyName?: string;
  status?: string;
  memberOf?: string[] | null;
  updatedAt?: string;
}

/** `GET /groups/{group}`. */
export interface GroupRecord {
  name?: string;
  status?: string;
  members?: string[] | null;
  /** The policies of the group, separated by commas. */
  policy?: string;
  updatedAt?: string;
}

/** `GET /service-accounts` lists these; `GET /service-accounts/{key}` answers `ServiceAccountRecord`. */
export interface ServiceAccountEntry {
  accessKey?: string;
  parentUser?: string;
  accountStatus?: string;
  name?: string;
  description?: string;
  expiration?: string | null;
  impliedPolicy?: boolean;
}

export interface ServiceAccountRecord {
  parentUser?: string;
  accountStatus?: string;
  impliedPolicy?: boolean;
  /** The policy document as JSON text. */
  policy?: string;
  name?: string;
  description?: string;
  expiration?: string | null;
}

/** What `PUT /service-accounts` takes. */
export interface ServiceAccountCreation {
  targetUser?: string;
  accessKey?: string;
  secretKey?: string;
  name?: string;
  description?: string;
  /** An IAM policy document (an object, not text). */
  policy?: unknown;
  expiration?: string;
}

/** What `POST /service-accounts/{key}` takes. */
export interface ServiceAccountChange {
  newPolicy?: unknown;
  newSecretKey?: string;
  newStatus?: string;
  newName?: string;
  newDescription?: string;
  newExpiration?: string;
}

export interface CreatedCredentials {
  accessKey: string;
  secretKey: string;
  sessionToken?: string;
  expiration?: string | null;
}

/** `GET /policy-mappings`: who has which policy. */
export interface PolicyEntities {
  userMappings?: { user: string; policies?: string[] | null }[] | null;
  groupMappings?: { group: string; policies?: string[] | null }[] | null;
  policyMappings?: { policy: string; users?: string[] | null; groups?: string[] | null }[] | null;
}
