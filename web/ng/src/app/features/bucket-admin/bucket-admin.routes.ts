import { Routes } from '@angular/router';

/**
 * Bucket administration tabs. Mount as the children of `buckets/:bucket`; every component reads the
 * `bucket` param through the parent route chain (see common/bucket-route.ts).
 *
 *   events       notification subscriptions
 *   replication  replication rules
 *   lifecycle    ILM rules (stub: swagger.yml has no lifecycle/tier operations)
 *   (the `access` tab is owned by features/buckets; access-audit components are kept for reuse)
 *   prefix       anonymous access rules per prefix (React tab `prefix`)
 */
const BUCKET_ADMIN_ROUTES: Routes = [
  {
    path: 'events',
    title: 'Events',
    loadComponent: () =>
      import('./events/events-tab/events-tab').then((m) => m.EventsTab),
  },
  {
    path: 'replication',
    title: 'Replication',
    loadComponent: () =>
      import('./replication/replication-tab/replication-tab').then(
        (m) => m.ReplicationTab,
      ),
  },
  {
    path: 'lifecycle',
    title: 'Lifecycle',
    loadComponent: () =>
      import('./lifecycle/lifecycle-tab/lifecycle-tab').then(
        (m) => m.LifecycleTab,
      ),
  },
  {
    path: 'prefix',
    title: 'Anonymous access',
    loadComponent: () =>
      import('./access-rules/access-rules-tab/access-rules-tab').then(
        (m) => m.AccessRulesTab,
      ),
  },
];

export default BUCKET_ADMIN_ROUTES;
