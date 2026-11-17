import { Routes } from '@angular/router';

/**
 * Object browser of one bucket. Mounted by the buckets feature under
 * `buckets/:bucket/objects`.
 *
 *   ?prefix=<folder/>                      current folder ("" is the bucket root)
 *   ?versions=1                            list every version
 *   details?key=<key>[&versionId=<id>]    details panel (feature object-details)
 */
export const OBJECTS_ROUTES: Routes = [
  {
    path: '',
    title: 'Objects',
    loadComponent: () =>
      import('./object-browser-page/object-browser-page').then(
        (m) => m.ObjectBrowserPage,
      ),
    children: [
      {
        path: 'details',
        loadChildren: () =>
          import('../object-details/object-details.routes').then(
            (m) => m.default,
          ),
      },
    ],
  },
];

export default OBJECTS_ROUTES;
