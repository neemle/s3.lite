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
