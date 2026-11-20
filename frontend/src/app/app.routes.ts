import { Routes } from '@angular/router';
import { authGuard } from './core/auth.guard';

export const routes: Routes = [
  { path: 'login', loadComponent: () => import('./pages/login').then((m) => m.Login), title: 'Sign in' },
  {
    path: '',
    canActivate: [authGuard],
    loadComponent: () => import('./pages/shell').then((m) => m.Shell),
    children: [
      { path: '', pathMatch: 'full', redirectTo: 'objects' },
      { path: 'objects', loadComponent: () => import('./pages/buckets').then((m) => m.Buckets), title: 'Buckets' },
      { path: 'objects/:bucket', loadComponent: () => import('./pages/objects').then((m) => m.Objects), title: 'Objects' },
      {
        path: 'admin',
        children: [
          { path: '', pathMatch: 'full', redirectTo: 'dashboard' },
          { path: 'dashboard', loadComponent: () => import('./pages/admin/dashboard').then((m) => m.Dashboard), title: 'Dashboard' },
          { path: 'users', loadComponent: () => import('./pages/admin/users').then((m) => m.Users), title: 'Users' },
          { path: 'groups', loadComponent: () => import('./pages/admin/groups').then((m) => m.Groups), title: 'Groups' },
          { path: 'policies', loadComponent: () => import('./pages/admin/policies').then((m) => m.Policies), title: 'Policies' },
          { path: 'service-accounts', loadComponent: () => import('./pages/admin/service-accounts').then((m) => m.ServiceAccounts), title: 'Service accounts' },
          { path: 'pools', loadComponent: () => import('./pages/admin/pools').then((m) => m.Pools), title: 'Pools' },
          { path: 'tiers', loadComponent: () => import('./pages/admin/tiers').then((m) => m.Tiers), title: 'Tiers' },
          { path: 'config', loadComponent: () => import('./pages/admin/config').then((m) => m.Config), title: 'Configuration' },
        ],
      },
    ],
  },
  { path: '**', redirectTo: '' },
];
