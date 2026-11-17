/** Admin actions the access screens gate on (ported from the React console permission lists). */
export const ACCESS_SCOPES = {
  listPolicies: 'admin:ListUserPolicies',
  getPolicy: 'admin:GetPolicy',
  createPolicy: 'admin:CreatePolicy',
  deletePolicy: 'admin:DeletePolicy',
  listUsers: 'admin:ListUsers',
  getUser: 'admin:GetUser',
  listGroups: 'admin:ListGroups',
  getGroup: 'admin:GetGroup',
  createUser: 'admin:CreateUser',
  createServiceAccount: 'admin:CreateServiceAccount',
  updateServiceAccount: 'admin:UpdateServiceAccount',
  removeServiceAccount: 'admin:RemoveServiceAccount',
  listServiceAccounts: 'admin:ListServiceAccounts',
} as const;
