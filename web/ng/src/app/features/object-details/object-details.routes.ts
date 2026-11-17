import { Routes } from '@angular/router';

/**
 * Object details side panel. The object browser mounts this array under its `details` child path:
 *
 *   { path: 'details', loadChildren: () => import('../object-details/object-details.routes') }
 *
 * Inputs are read from the router, not from component inputs:
 *   bucket     route param `bucket` of any ancestor route (e.g. `buckets/:bucket/...`)
 *   key        query param, the full object key
 *   versionId  query param, optional; absent means the latest version
 * Closing the panel navigates one level above the route that hosts these children and drops
 * `key` and `versionId` from the query string.
 */
const OBJECT_DETAILS_ROUTES: Routes = [
  {
    path: '',
    title: 'Object details',
    loadComponent: () =>
      import('./object-details-panel/object-details-panel').then(
        (m) => m.ObjectDetailsPanel,
      ),
  },
];

export default OBJECT_DETAILS_ROUTES;
export { OBJECT_DETAILS_ROUTES };
