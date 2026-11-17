import { Routes } from '@angular/router';

/**
 * Routes mounted under the shell menu leaf `identity/ldap/configuration`
 * (featureRoutes key 'identity/ldap/configuration'):
 *   identity/ldap/configuration                     LDAP configuration and Entities tabs
 */
export const LDAP_ROUTES: Routes = [
  {
    path: '',
    pathMatch: 'full',
    title: 'LDAP',
    loadComponent: () =>
      import('./ldap-config-page/ldap-config-page').then(
        (m) => m.LdapConfigPage,
      ),
  },
];

export default LDAP_ROUTES;
