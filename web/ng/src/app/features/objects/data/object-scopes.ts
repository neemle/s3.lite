import { SCOPES } from '../../../core/permissions/scopes';

/** Scope sets (any-of) the browser gates its actions on, as in the React console. */
export const OBJECT_SCOPES = {
  list: [SCOPES.s3ListBucket, SCOPES.s3ListAll],
  upload: [SCOPES.s3PutObject, SCOPES.s3PutAll],
  download: ['s3:GetObject', 's3:Get*'],
  remove: [SCOPES.s3DeleteObject],
  bypassGovernance: ['s3:BypassGovernanceRetention'],
} as const;
