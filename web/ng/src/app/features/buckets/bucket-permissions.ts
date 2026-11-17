import { Injectable, inject } from '@angular/core';
import { PermissionService } from '../../core/permissions/permission.service';
import { SCOPES } from '../../core/permissions/scopes';

/** Scope groups the bucket screens gate on (ported from the React console permission lists). */
export const BUCKET_SCOPES = {
  list: [SCOPES.s3ListBucket, SCOPES.s3ListAll],
  remove: ['s3:DeleteBucket', 's3:ForceDeleteBucket'],
  getPolicy: ['s3:GetBucketPolicy', 's3:Get*'],
  putPolicy: ['s3:PutBucketPolicy', 's3:Put*'],
  putVersioning: ['s3:PutBucketVersioning', 's3:Put*'],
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

  /** Does the user hold any of the scopes on the bucket? */
  allows(bucket: string, scopes: readonly string[]): boolean {
    return this.permissions.has(bucket, scopes);
  }

  canDelete(bucket: string): boolean {
    return this.allows(bucket, BUCKET_SCOPES.remove);
  }

  canBrowse(bucket: string): boolean {
    return this.allows(bucket, BUCKET_SCOPES.list);
  }
}
