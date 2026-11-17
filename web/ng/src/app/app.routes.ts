import { Routes } from '@angular/router';
import { sessionGuard } from './core/auth/session-guard';
import { shellRoutes } from './pages/shell.routes';

export const routes: Routes = [
  {
    path: 'login',
    title: 'Login',
    loadComponent: () =>
      import('./pages/login-page/login-page').then((m) => m.LoginPage),
  },
  {
    path: 'oauth_callback',
    title: 'Login',
    loadComponent: () =>
      import('./pages/oauth-callback-page/oauth-callback-page').then(
        (m) => m.OauthCallbackPage,
      ),
  },
  {
    path: 'logout',
    title: 'Logout',
    loadComponent: () =>
      import('./pages/logout-page/logout-page').then((m) => m.LogoutPage),
  },
  {
    path: '',
    canActivate: [sessionGuard],
    loadComponent: () =>
      import('./features/shell/shell-layout/shell-layout').then(
        (m) => m.ShellLayout,
      ),
    children: shellRoutes,
  },
];
