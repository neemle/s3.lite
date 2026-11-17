/** A permission requirement: any one of the scopes, or all of them with `matchAll`. */
export interface ScopeSpec {
  readonly scopes: readonly string[];
  readonly matchAll: boolean;
}

function anyOf(...scopes: string[]): ScopeSpec {
  return { scopes, matchAll: false };
}

function allOf(...scopes: string[]): ScopeSpec {
  return { scopes, matchAll: true };
}

/** Requirements per action, mirroring the React `SecureComponent` scopes (IAM_SCOPES). */
export const BUCKET_ACCESS = {
  readEvents: anyOf('s3:GetBucketNotification', 's3:Get*'),
  writeEvents: allOf('s3:PutBucketNotification', 's3:Put*', 'admin:ServerInfo'),
  readReplication: anyOf('s3:GetReplicationConfiguration', 's3:Get*'),
  writeReplication: allOf('s3:PutReplicationConfiguration', 's3:Put*'),
  readRules: anyOf('s3:GetBucketPolicy', 's3:Get*'),
  addRule: allOf(
    's3:GetBucketPolicy',
    's3:PutBucketPolicy',
    's3:Get*',
    's3:Put*',
  ),
  editRule: anyOf('s3:PutBucketPolicy', 's3:Put*'),
  deleteRule: anyOf('s3:DeleteBucketPolicy'),
  listPolicies: anyOf('admin:ListUserPolicies'),
  listUsers: allOf('admin:GetPolicy', 'admin:ListUsers', 'admin:ListGroups'),
  openPolicy: allOf('admin:GetPolicy', 'admin:ListUsers', 'admin:ListGroups'),
  openUser: anyOf('admin:GetUser'),
} as const;
