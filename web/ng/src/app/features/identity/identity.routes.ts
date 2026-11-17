import { Routes } from '@angular/router';

/**
 * Identity routes (users and groups). Child paths are relative to the `identity` segment:
 *
 *   users            user list
 *   users/add        create a user
 *   users/:user      user details (groups, service accounts, policies)
 *   groups           group list
 *   groups/add       create a group
 *   groups/:group    group details (members, policies)
 *
 * `users/add` and `groups/add` are declared before the `:param` routes so they win.
 * Not owned here: `users/new-user-sa/:user` (create an access key for a user).
 */
export const IDENTITY_ROUTES: Routes = [
  { path: '', pathMatch: 'full', redirectTo: 'users' },
  {
    path: 'users',
    pathMatch: 'full',
    title: 'Users',
    loadComponent: () =>
      import('./users/user-list/user-list').then((m) => m.UserList),
  },
  {
    path: 'users/add',
    title: 'Create user',
    loadComponent: () =>
      import('./users/user-add/user-add').then((m) => m.UserAdd),
  },
  {
    path: 'users/:user',
    title: 'User',
    loadComponent: () =>
      import('./users/user-details/user-details').then((m) => m.UserDetails),
  },
  {
    path: 'groups',
    pathMatch: 'full',
    title: 'Groups',
    loadComponent: () =>
      import('./groups/group-list/group-list').then((m) => m.GroupList),
  },
  {
    path: 'groups/add',
    title: 'Create group',
    loadComponent: () =>
      import('./groups/group-add/group-add').then((m) => m.GroupAdd),
  },
  {
    path: 'groups/:group',
    title: 'Group',
    loadComponent: () =>
      import('./groups/group-details/group-details').then(
        (m) => m.GroupDetails,
      ),
  },
];

export default IDENTITY_ROUTES;
