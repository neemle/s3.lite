/** UI scopes (held on the `console-ui` resource) that gate the admin screens. */
export const ADMIN_SCOPES = {
  serverInfo: 'admin:ServerInfo',
  configUpdate: 'admin:ConfigUpdate',
  kmsAll: 'kms:*',
  kmsStatus: 'kms:Status',
  kmsMetrics: 'kms:Metrics',
  kmsApis: 'kms:API',
  kmsVersion: 'kms:Version',
  kmsCreateKey: 'kms:CreateKey',
  kmsListKeys: 'kms:ListKeys',
  kmsImportKey: 'kms:ImportKey',
} as const;

/** Scopes of which at least one opens the KMS pages (`kms:*` is not expanded by the grants). */
export function kmsScopes(...actions: string[]): string[] {
  return [ADMIN_SCOPES.kmsAll, ...actions];
}
