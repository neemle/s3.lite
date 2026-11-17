import { Routes } from '@angular/router';

/**
 * Routes under the shell route `buckets`:
 *   buckets                          bucket list
 *   buckets/:bucket/summary          Summary tab (this feature)
 *   buckets/:bucket/access           Access tab (this feature)
 *   buckets/:bucket/objects/...      Objects tab (features/objects, OBJECTS_ROUTES)
 *   buckets/:bucket/events|replication|lifecycle   (features/bucket-admin, BUCKET_ADMIN_ROUTES)
 */
export const BUCKETS_ROUTES: Routes = [
  {
    path: '',
    pathMatch: 'full',
    title: 'Buckets',
    loadComponent: () =>
      import('./bucket-list/bucket-list').then((m) => m.BucketList),
  },
  {
    path: ':bucket',
    loadComponent: () =>
      import('./bucket-details/bucket-details').then((m) => m.BucketDetails),
    children: [
      { path: '', pathMatch: 'full', redirectTo: 'summary' },
      {
        path: 'summary',
        title: 'Bucket summary',
        loadComponent: () =>
          import('./bucket-summary/bucket-summary').then(
            (m) => m.BucketSummary,
          ),
      },
      {
        path: 'objects',
        loadChildren: () => import('../objects/objects.routes'),
      },
      {
        path: 'access',
        title: 'Bucket access',
        loadComponent: () =>
          import('./bucket-access/bucket-access').then((m) => m.BucketAccess),
      },
      {
        // Declares the paths `events`, `replication` and `lifecycle` itself.
        path: '',
        loadChildren: () => import('../bucket-admin/bucket-admin.routes'),
      },
    ],
  },
];

export default BUCKETS_ROUTES;
