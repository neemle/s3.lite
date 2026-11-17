/** Resource key under which the server lists UI-level (console) grants. */
export const CONSOLE_UI_RESOURCE = 'console-ui';
export const S3_ALL_RESOURCES = 'arn:aws:s3:::*';

export const SCOPES = {
  s3All: 's3:*',
  adminAll: 'admin:*',
  kmsAll: 'kms:*',
  s3ListBucket: 's3:ListBucket',
  s3ListAll: 's3:List*',
  s3PutObject: 's3:PutObject',
  s3PutAll: 's3:Put*',
  s3DeleteObject: 's3:DeleteObject',
  s3CreateBucket: 's3:CreateBucket',
  adminListUsers: 'admin:ListUsers',
  adminListGroups: 'admin:ListGroups',
  adminListUserPolicies: 'admin:ListUserPolicies',
  adminServerInfo: 'admin:ServerInfo',
  adminConfigUpdate: 'admin:ConfigUpdate',
  adminConsoleLog: 'admin:ConsoleLog',
  adminHealthInfo: 'admin:OBDInfo',
  adminCreateServiceAccount: 'admin:CreateServiceAccount',
} as const;
