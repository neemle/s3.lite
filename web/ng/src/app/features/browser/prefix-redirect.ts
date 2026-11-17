import { inject } from '@angular/core';
import {
  RedirectFunction,
  Router,
  UrlMatchResult,
  UrlSegment,
  UrlTree,
} from '@angular/router';

/** Matches a bucket followed by at least one folder segment: `a-bucket/photos/2024`. */
export function folderPathMatcher(
  segments: UrlSegment[],
): UrlMatchResult | null {
  return segments.length >= 2 ? { consumed: segments } : null;
}

/**
 * `/browser/:bucket/a/b` (the React folder URL) -> `/browser/:bucket?prefix=a/b/`, the contract of
 * the objects feature. Other query parameters (`versions`, ...) are kept. Expects the segments
 * consumed by `folderPathMatcher`: the bucket first, then the folders.
 */
export const prefixRedirect: RedirectFunction = (route): UrlTree => {
  const [bucket = '', ...folders] = route.url.map((segment) => segment.path);
  const parts = folders.filter(Boolean);
  const prefix = parts.length > 0 ? `${parts.join('/')}/` : null;
  return inject(Router).createUrlTree(['/browser', bucket], {
    queryParams: { ...route.queryParams, prefix },
  });
};
