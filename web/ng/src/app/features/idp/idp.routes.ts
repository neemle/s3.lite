import { Routes } from '@angular/router';

/**
 * Routes mounted under the shell menu leaf `identity/idp/openid/configurations`
 * (featureRoutes key 'identity/idp/openid/configurations'):
 *   identity/idp/openid/configurations              OpenID configuration list
 *   identity/idp/openid/configurations/add-idp      create a configuration
 *   identity/idp/openid/configurations/:idpName     view / edit / enable / delete (`_` = Default)
 *
 * The LDAP screen lives under the other menu leaf: see LDAP_ROUTES (ldap.routes.ts).
 */
export const IDP_ROUTES: Routes = [
  {
    path: '',
    pathMatch: 'full',
    title: 'OpenID configurations',
    loadComponent: () => import('./idp-list/idp-list').then((m) => m.IdpList),
  },
  {
    path: 'add-idp',
    title: 'Create OpenID configuration',
    loadComponent: () => import('./idp-add/idp-add').then((m) => m.IdpAdd),
  },
  {
    path: ':idpName',
    title: 'OpenID configuration',
    loadComponent: () =>
      import('./idp-details/idp-details').then((m) => m.IdpDetails),
  },
];

export { LDAP_ROUTES } from './ldap.routes';

export default IDP_ROUTES;
