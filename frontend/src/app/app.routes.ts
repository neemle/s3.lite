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
      { path: 'overview', loadComponent: () => import('./admin/overview-page').then((m) => m.OverviewPage), title: 'Overview' },
      { path: 'buckets', loadComponent: () => import('./admin/buckets-page').then((m) => m.AdminBucketsPage), title: 'Buckets' },
      { path: 'drives', loadComponent: () => import('./admin/drives-page').then((m) => m.DrivesPage), title: 'Drives and pools' },
      { path: 'tiers', loadComponent: () => import('./admin/tiers-page').then((m) => m.TiersPage), title: 'Remote tiers' },
      { path: 'users', loadComponent: () => import('./admin/users-page').then((m) => m.UsersPage), title: 'Users' },
      { path: 'groups', loadComponent: () => import('./admin/groups-page').then((m) => m.GroupsPage), title: 'Groups' },
      { path: 'policies', loadComponent: () => import('./admin/policies-page').then((m) => m.PoliciesPage), title: 'Permissions' },
      { path: 'keys', loadComponent: () => import('./admin/keys-page').then((m) => m.KeysPage), title: 'Access keys' },
      { path: 'settings', loadComponent: () => import('./admin/settings-page').then((m) => m.SettingsPage), title: 'Settings' },
      { path: 'health', loadComponent: () => import('./admin/health-page').then((m) => m.HealthPage), title: 'Health and healing' },
    ],
  },
  { path: '', pathMatch: 'full', redirectTo: 'files' },
  { path: '**', redirectTo: 'files' },
];
