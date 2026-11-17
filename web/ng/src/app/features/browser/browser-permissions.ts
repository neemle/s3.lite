import { inject } from '@angular/core';
import { CanMatchFn } from '@angular/router';
import { PermissionService } from '../../core/permissions/permission.service';
import { SCOPES } from '../../core/permissions/scopes';

/** Scopes of which one lets the user see the bucket list (the React console `S3_LIST_BUCKET` pair). */
export const LIST_BUCKET_SCOPES = [SCOPES.s3ListBucket, SCOPES.s3ListAll];

/** Create-bucket is checked against any resource, as the bucket does not exist yet. */
export const CREATE_BUCKET_SCOPES = [SCOPES.s3CreateBucket];

export const canCreateBucket: CanMatchFn = () =>
  inject(PermissionService).has('*', CREATE_BUCKET_SCOPES);
