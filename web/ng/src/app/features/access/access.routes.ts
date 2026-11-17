import { Routes } from '@angular/router';

/**
 * Routes of the access feature. The paths are declared in full, so the array is
 * mounted at the shell root (or under an empty path):
 *   policies                list, search, create (dialog)
 *   policies/:policy        summary, edit JSON, users, groups, delete
 *   access-keys             list, create (dialog), bulk delete
 *   access-keys/:accessKey  edit / delete one access key
 *   account                 own password change
 * Menu permission gating (canMatch) is applied by the shell for `policies` and
 * `access-keys`; each screen also gates its own actions with PermissionService.can().
 */
export const ACCESS_ROUTES: Routes = [
  {
    path: 'policies',
    title: 'Policies',
    loadComponent: () =>
      import('./policies/policy-list/policy-list').then((m) => m.PolicyList),
  },
  {
    path: 'policies/:policy',
    title: 'Policy',
    loadComponent: () =>
      import('./policies/policy-details/policy-details').then(
        (m) => m.PolicyDetails,
      ),
  },
  {
    path: 'access-keys',
    title: 'Access Keys',
    loadComponent: () =>
      import('./access-keys/access-key-list/access-key-list').then(
        (m) => m.AccessKeyList,
      ),
  },
  {
    path: 'access-keys/:accessKey',
    title: 'Access key',
    loadComponent: () =>
      import('./access-keys/access-key-details/access-key-details').then(
        (m) => m.AccessKeyDetails,
      ),
  },
  {
    path: 'account',
    title: 'Account',
    loadComponent: () =>
      import('./account/account-page/account-page').then((m) => m.AccountPage),
  },
];

export default ACCESS_ROUTES;
