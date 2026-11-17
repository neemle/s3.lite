import { Routes } from '@angular/router';

/**
 * Routes of the shell menu leaf `settings/configurations` (mounted through `featureRoutes`).
 * Paths are relative to it:
 *
 *   settings/configurations              redirects to `region`
 *   settings/configurations/:subsystem   one tab: region, compression, api, heal, scanner, etcd,
 *                                        logger_webhook, audit_webhook or audit_kafka
 *
 * `settings/event-destinations` is a separate menu leaf and is not part of this feature.
 */
export const SETTINGS_ROUTES: Routes = [
  {
    path: '',
    loadComponent: () =>
      import('./settings-page/settings-page').then((m) => m.SettingsPage),
    children: [
      { path: '', pathMatch: 'full', redirectTo: 'region' },
      {
        path: ':subsystem',
        title: 'Configuration',
        loadComponent: () =>
          import('./subsystem-form/subsystem-form').then(
            (m) => m.SubsystemForm,
          ),
      },
    ],
  },
];

export default SETTINGS_ROUTES;
