import { BUCKET_SCOPES, BucketPermissions } from '../bucket-permissions';

export interface BucketTab {
  readonly path: string;
  readonly label: string;
  readonly disabled: boolean;
}

/** Tabs of the bucket details page; a tab the user cannot use stays visible but disabled. */
export function bucketTabs(
  permissions: BucketPermissions,
  bucket: string,
  distributed: boolean,
): BucketTab[] {
  const allows = (scopes: readonly string[]) =>
    permissions.allows(bucket, scopes);
  return [
    { path: 'summary', label: 'Summary', disabled: false },
    {
      path: 'objects',
      label: 'Objects',
      disabled: !permissions.canBrowse(bucket),
    },
    {
      path: 'events',
      label: 'Events',
      disabled: !allows(BUCKET_SCOPES.events),
    },
    {
      path: 'replication',
      label: 'Replication',
      disabled: !distributed || !allows(BUCKET_SCOPES.replication),
    },
    {
      path: 'lifecycle',
      label: 'Lifecycle',
      disabled: !allows(BUCKET_SCOPES.lifecycle),
    },
    {
      path: 'access',
      label: 'Access',
      disabled: !allows(BUCKET_SCOPES.access),
    },
  ];
}
