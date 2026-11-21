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
import { Injectable, inject } from '@angular/core';
import { PermissionService } from '../../core/permissions/permission.service';
import { CONSOLE_UI_RESOURCE, SCOPES } from '../../core/permissions/scopes';

/** Scope groups the bucket screens gate on (ported from the React console permission lists). */
export const BUCKET_SCOPES = {
  list: [SCOPES.s3ListBucket, SCOPES.s3ListAll],
  remove: ['s3:DeleteBucket', 's3:ForceDeleteBucket'],
  getPolicy: ['s3:GetBucketPolicy', 's3:Get*'],
  putPolicy: ['s3:PutBucketPolicy', 's3:Put*'],
  putVersioning: ['s3:PutBucketVersioning', 's3:Put*'],
  putTags: ['s3:PutBucketTagging', 's3:Put*'],
  putRetention: ['s3:PutBucketObjectLockConfiguration', 's3:Put*'],
  putEncryption: ['s3:PutEncryptionConfiguration', 's3:Put*'],
  putQuota: ['admin:SetBucketQuota'],
  getQuota: ['admin:GetBucketQuota'],
  events: [
    's3:GetBucketNotification',
    's3:PutBucketNotification',
    's3:Get*',
    's3:Put*',
  ],
  replication: [
    's3:GetReplicationConfiguration',
    's3:PutReplicationConfiguration',
    's3:Get*',
    's3:Put*',
  ],
  lifecycle: [
    's3:GetLifecycleConfiguration',
    's3:PutLifecycleConfiguration',
    's3:Get*',
    's3:Put*',
  ],
  access: [
    'admin:GetPolicy',
    SCOPES.adminListUserPolicies,
    SCOPES.adminListUsers,
  ],
} as const;

/** Permission questions of the bucket screens, answered from the reactive session grants. */
@Injectable({ providedIn: 'root' })
export class BucketPermissions {
  private readonly permissions = inject(PermissionService);

  /** Create-bucket is checked against any resource, as the bucket does not exist yet. */
  canCreate(): boolean {
    return this.permissions.has('*', [SCOPES.s3CreateBucket]);
  }

  canListBuckets(): boolean {
    return this.permissions.has('*', BUCKET_SCOPES.list);
  }

  /**
   * Does the user hold any of the scopes on the bucket? Actions of the admin API (`admin:`) are not tied to a resource: the
   * session lists them under the console key only.
   */
  allows(bucket: string, scopes: readonly string[]): boolean {
    const admin = scopes.filter((scope) => scope.startsWith('admin:'));
    const others = scopes.filter((scope) => !scope.startsWith('admin:'));
    return (
      (others.length > 0 && this.permissions.has(bucket, others)) ||
      (admin.length > 0 && this.permissions.has(CONSOLE_UI_RESOURCE, admin))
    );
  }

  canDelete(bucket: string): boolean {
    return this.allows(bucket, BUCKET_SCOPES.remove);
  }

  canBrowse(bucket: string): boolean {
    return this.allows(bucket, BUCKET_SCOPES.list);
  }
}
