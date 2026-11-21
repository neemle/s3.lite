// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
import { PermissionService } from '../../../core/permissions/permission.service';
import { baseName } from './format';

/** What the signed-in user may do with one object; mirrors the React ObjectDetailPanel checks. */
export interface ObjectCapabilities {
  readonly get: boolean;
  readonly setTags: boolean;
  readonly setLegalHold: boolean;
  readonly readLegalHold: boolean;
  readonly setRetention: boolean;
  readonly readRetention: boolean;
  readonly listVersions: boolean;
  readonly delete: boolean;
  readonly bypassGovernance: boolean;
}

const GET = ['s3:GetObject', 's3:Get*'] as const;
const PUT_TAGS = ['s3:PutObjectTagging', 's3:Put*'] as const;
const LEGAL_HOLD_PUT = ['s3:PutObjectLegalHold', 's3:Put*'] as const;
const LEGAL_HOLD_GET = ['s3:GetObjectLegalHold', 's3:Get*'] as const;
const RETENTION_GET = ['s3:GetObjectRetention', 's3:Get*'] as const;
const RETENTION_PUT = ['s3:PutObjectRetention', 's3:Put*'] as const;
const VERSIONS = [
  's3:GetBucketVersioning',
  's3:PutBucketVersioning',
  's3:GetObjectVersion',
  's3:Get*',
  's3:Put*',
] as const;

/** Resources a policy may name: the bucket, the leaf name and the full bucket/key path. */
export function objectResources(bucket: string, key: string): string[] {
  return [bucket, baseName(key), `${bucket}/${key}`];
}

function anyOf(
  perm: PermissionService,
  scopes: readonly string[],
  resources: string[],
): boolean {
  return scopes.some((scope) => perm.can(scope, resources));
}

export function objectCapabilities(
  perm: PermissionService,
  bucket: string,
  key: string,
): ObjectCapabilities {
  const resources = objectResources(bucket, key);
  const onBucket = [bucket];
  return {
    get: anyOf(perm, GET, resources),
    setTags: anyOf(perm, PUT_TAGS, resources),
    setLegalHold: anyOf(perm, LEGAL_HOLD_PUT, onBucket),
    readLegalHold: anyOf(perm, LEGAL_HOLD_GET, onBucket),
    setRetention:
      anyOf(perm, RETENTION_GET, resources) &&
      anyOf(perm, RETENTION_PUT, resources),
    readRetention: anyOf(perm, RETENTION_GET, onBucket),
    listVersions: anyOf(perm, VERSIONS, resources),
    delete: perm.can('s3:DeleteObject', resources),
    bypassGovernance: perm.can('s3:BypassGovernanceRetention', onBucket),
  };
}
