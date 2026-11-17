import { SCOPES } from '../../../core/permissions/scopes';

export interface MenuItem {
  readonly id: string;
  readonly label: string;
  readonly icon: string;
  /** In-app route (no leading slash) or, with `external`, an absolute URL. */
  readonly path?: string;
  readonly external?: boolean;
  /** Any of these UI scopes makes the item visible; none means always visible. */
  readonly scopes?: readonly string[];
  readonly requiresFeature?: 'kms';
  readonly hiddenByFeature?: 'ldap';
  readonly children?: readonly MenuItem[];
}

export interface MenuGroup {
  readonly label: string;
  readonly items: readonly MenuItem[];
}

const DOCS = 'https://min.io/docs/minio/linux/index.html?ref=con';

export const MENU: readonly MenuGroup[] = [
  {
    label: 'User',
    items: [
      {
        id: 'object-browser',
        label: 'Object Browser',
        icon: 'folder_open',
        path: 'browser',
      },
      {
        id: 'access-keys',
        label: 'Access Keys',
        icon: 'key',
        path: 'access-keys',
      },
      {
        id: 'docs',
        label: 'Documentation',
        icon: 'menu_book',
        path: DOCS,
        external: true,
      },
    ],
  },
  {
    label: 'Administrator',
    items: [
      { id: 'buckets', label: 'Buckets', icon: 'inventory_2', path: 'buckets' },
      {
        id: 'policies',
        label: 'Policies',
        icon: 'policy',
        path: 'policies',
        scopes: [SCOPES.adminListUserPolicies],
      },
      {
        id: 'identity',
        label: 'Identity',
        icon: 'badge',
        children: [
          {
            id: 'users',
            label: 'Users',
            icon: 'person',
            path: 'identity/users',
            scopes: [SCOPES.adminListUsers],
            hiddenByFeature: 'ldap',
          },
          {
            id: 'groups',
            label: 'Groups',
            icon: 'group',
            path: 'identity/groups',
            scopes: [SCOPES.adminListGroups],
            hiddenByFeature: 'ldap',
          },
          {
            id: 'openid',
            label: 'OpenID',
            icon: 'hub',
            path: 'identity/idp/openid/configurations',
            scopes: [SCOPES.adminConfigUpdate],
          },
          {
            id: 'ldap',
            label: 'LDAP',
            icon: 'account_tree',
            path: 'identity/ldap/configuration',
            scopes: [SCOPES.adminConfigUpdate],
          },
        ],
      },
      {
        id: 'monitoring',
        label: 'Monitoring',
        icon: 'monitoring',
        children: [
          {
            id: 'metrics',
            label: 'Metrics',
            icon: 'insights',
            path: 'tools/metrics',
            scopes: [SCOPES.adminServerInfo],
          },
          {
            id: 'logs',
            label: 'Logs',
            icon: 'receipt_long',
            path: 'tools/logs',
            scopes: [SCOPES.adminConsoleLog],
          },
          {
            id: 'audit',
            label: 'Audit',
            icon: 'fact_check',
            path: 'tools/audit-logs',
            scopes: [SCOPES.adminHealthInfo],
          },
          {
            id: 'kms-status',
            label: 'Encryption',
            icon: 'enhanced_encryption',
            path: 'kms/status',
            scopes: [SCOPES.kmsAll],
            requiresFeature: 'kms',
          },
        ],
      },
      {
        id: 'events',
        label: 'Events',
        icon: 'notifications',
        path: 'settings/event-destinations',
        scopes: [SCOPES.adminServerInfo, SCOPES.adminConfigUpdate],
      },
      {
        id: 'kms-keys',
        label: 'Encryption',
        icon: 'lock',
        path: 'kms/keys',
        scopes: [SCOPES.kmsAll],
        requiresFeature: 'kms',
      },
      {
        id: 'configuration',
        label: 'Configuration',
        icon: 'settings',
        path: 'settings/configurations',
        scopes: [SCOPES.adminConfigUpdate],
      },
      { id: 'license', label: 'License', icon: 'verified', path: 'license' },
    ],
  },
];

/** Every in-app leaf of the menu; the shell routes are generated from these. */
export function menuLeaves(groups: readonly MenuGroup[] = MENU): MenuItem[] {
  const flatten = (item: MenuItem): MenuItem[] =>
    item.children ? item.children.flatMap(flatten) : [item];
  return groups
    .flatMap((group) => group.items.flatMap(flatten))
    .filter((i) => !i.external);
}
