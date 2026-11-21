import { Routes } from '@angular/router';
import { adminGuard, authGuard } from './core/auth.guard';

/**
 * Two areas, each with a frame of its own. `/files` is where a person works with their files; `/admin` is where an
 * administrator runs the storage. The login page is outside of both.
 */
export const routes: Routes = [
  { path: 'login', loadComponent: () => import('./login/login').then((m) => m.Login), title: 'login.title' },
  {
    path: 'files',
    canActivate: [authGuard],
    loadComponent: () => import('./shell/user-shell').then((m) => m.UserShell),
    children: [
      { path: '', pathMatch: 'full', loadComponent: () => import('./files/buckets-page').then((m) => m.BucketsPage), title: 'files.title' },
      { path: ':bucket', loadComponent: () => import('./files/browser-page').then((m) => m.BrowserPage), title: 'user.files' },
    ],
  },
  {
    path: 'admin',
    canActivate: [authGuard, adminGuard],
    loadComponent: () => import('./shell/admin-shell').then((m) => m.AdminShell),
    children: [
      { path: '', pathMatch: 'full', redirectTo: 'overview' },
      { path: 'overview', loadComponent: () => import('./admin/overview-page').then((m) => m.OverviewPage), title: 'nav.overview' },
      { path: 'buckets', loadComponent: () => import('./admin/buckets-page').then((m) => m.AdminBucketsPage), title: 'nav.buckets' },
      { path: 'drives', loadComponent: () => import('./admin/drives-page').then((m) => m.DrivesPage), title: 'nav.drives' },
      { path: 'tiers', loadComponent: () => import('./admin/tiers-page').then((m) => m.TiersPage), title: 'nav.tiers' },
      { path: 'users', loadComponent: () => import('./admin/users-page').then((m) => m.UsersPage), title: 'nav.users' },
      { path: 'groups', loadComponent: () => import('./admin/groups-page').then((m) => m.GroupsPage), title: 'nav.groups' },
      { path: 'policies', loadComponent: () => import('./admin/policies-page').then((m) => m.PoliciesPage), title: 'nav.policies' },
      { path: 'keys', loadComponent: () => import('./admin/keys-page').then((m) => m.KeysPage), title: 'nav.keys' },
      { path: 'settings', loadComponent: () => import('./admin/settings-page').then((m) => m.SettingsPage), title: 'nav.settings' },
      { path: 'health', loadComponent: () => import('./admin/health-page').then((m) => m.HealthPage), title: 'nav.health' },
    ],
  },
  { path: '', pathMatch: 'full', redirectTo: 'files' },
  { path: '**', redirectTo: 'files' },
];
