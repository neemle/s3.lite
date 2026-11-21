import { Routes } from '@angular/router';
import { adminGuard, authGuard } from './core/auth.guard';

/**
 * Two areas, each with a frame of its own. `/files` is where a person works with their files; `/admin` is where an
 * administrator runs the storage. The login page is outside of both.
 */
export const routes: Routes = [
  { path: 'login', loadComponent: () => import('./login/login').then((m) => m.Login), title: 'Sign in' },
  {
    path: 'files',
    canActivate: [authGuard],
    loadComponent: () => import('./shell/user-shell').then((m) => m.UserShell),
    children: [
      { path: '', pathMatch: 'full', loadComponent: () => import('./files/buckets-page').then((m) => m.BucketsPage), title: 'Files' },
      { path: ':bucket', loadComponent: () => import('./files/browser-page').then((m) => m.BrowserPage), title: 'Files' },
    ],
  },
  {
    path: 'admin',
    canActivate: [authGuard, adminGuard],
    loadComponent: () => import('./shell/admin-shell').then((m) => m.AdminShell),
    children: [
      { path: '', pathMatch: 'full', redirectTo: 'overview' },
      { path: 'overview', loadComponent: () => import('./pages/admin/dashboard').then((m) => m.Dashboard), title: 'Overview' },
      { path: 'buckets', loadComponent: () => import('./pages/admin/dashboard').then((m) => m.Dashboard), title: 'Buckets' },
      { path: 'drives', loadComponent: () => import('./pages/admin/pools').then((m) => m.Pools), title: 'Drives and pools' },
      { path: 'tiers', loadComponent: () => import('./pages/admin/tiers').then((m) => m.Tiers), title: 'Remote tiers' },
      { path: 'users', loadComponent: () => import('./pages/admin/users').then((m) => m.Users), title: 'Users' },
      { path: 'groups', loadComponent: () => import('./pages/admin/groups').then((m) => m.Groups), title: 'Groups' },
      { path: 'policies', loadComponent: () => import('./pages/admin/policies').then((m) => m.Policies), title: 'Permissions' },
      { path: 'keys', loadComponent: () => import('./pages/admin/service-accounts').then((m) => m.ServiceAccounts), title: 'Access keys' },
      { path: 'settings', loadComponent: () => import('./pages/admin/config').then((m) => m.Config), title: 'Settings' },
      { path: 'health', loadComponent: () => import('./pages/admin/dashboard').then((m) => m.Dashboard), title: 'Health and healing' },
    ],
  },
  { path: '', pathMatch: 'full', redirectTo: 'files' },
  { path: '**', redirectTo: 'files' },
];
