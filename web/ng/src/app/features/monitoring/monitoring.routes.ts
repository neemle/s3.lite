import { Route, Routes } from '@angular/router';

const metrics = () =>
  import('./metrics-page/metrics-page').then((m) => m.MetricsPage);
const logs = () => import('./logs-page/logs-page').then((m) => m.LogsPage);
const audit = () => import('./audit-page/audit-page').then((m) => m.AuditPage);

function page(
  path: string,
  title: string,
  load: Route['loadComponent'],
): Route {
  return { path, pathMatch: 'full', title, loadComponent: load };
}

/**
 * Per-menu-leaf routes: the shell mounts one of these under the menu path itself
 * (`featureRoutes['tools/metrics']`, `['tools/logs']`, `['tools/audit-logs']`), so each is a
 * single page at the empty child path.
 */
export const METRICS_ROUTES: Routes = [page('', 'Metrics', metrics)];
export const LOGS_ROUTES: Routes = [page('', 'Logs', logs)];
export const AUDIT_LOGS_ROUTES: Routes = [page('', 'Audit Logs', audit)];

/**
 * The whole feature, to be mounted once under `tools`:
 *   tools                -> redirects to tools/metrics
 *   tools/metrics        Metrics dashboard (Info, Usage, Traffic, Resources tabs)
 *   tools/logs           Live console log stream
 *   tools/audit-logs     Audit (request info) log search
 */
export const MONITORING_ROUTES: Routes = [
  { path: '', pathMatch: 'full', redirectTo: 'metrics' },
  page('metrics', 'Metrics', metrics),
  page('logs', 'Logs', logs),
  page('audit-logs', 'Audit Logs', audit),
];

export default MONITORING_ROUTES;
