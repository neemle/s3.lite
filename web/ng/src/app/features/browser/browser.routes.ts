import { Routes } from '@angular/router';
import { canCreateBucket } from './browser-permissions';
import { folderPathMatcher, prefixRedirect } from './prefix-redirect';

/**
 * Routes under the shell route `browser` (the end-user object browser, landing page after login):
 *
 *   browser                          buckets the user may browse (+ create-bucket button)
 *   browser/add-bucket               the list with the shared create-bucket dialog open
 *   browser/:bucket                  object browser (features/objects, OBJECTS_ROUTES)
 *   browser/:bucket/details          object details panel, `?key=<key>[&versionId=<id>]`
 *   browser/:bucket/<folder>/...     React-style folder URL; redirected to `browser/:bucket?prefix=<folder>/`
 */
export const BROWSER_ROUTES: Routes = [
  {
    path: '',
    title: 'Object Browser',
    loadComponent: () =>
      import('./bucket-browser-list/bucket-browser-list').then(
        (m) => m.BucketBrowserList,
      ),
    children: [
      {
        path: 'add-bucket',
        canMatch: [canCreateBucket],
        loadComponent: () =>
          import('./add-bucket-launcher/add-bucket-launcher').then(
            (m) => m.AddBucketLauncher,
          ),
      },
    ],
  },
  {
    // Declares `` and `details` itself; a folder path below the bucket does not match it and
    // falls through to the folder route below.
    path: ':bucket',
    loadChildren: () => import('../objects/objects.routes'),
  },
  { matcher: folderPathMatcher, redirectTo: prefixRedirect },
];

export default BROWSER_ROUTES;
