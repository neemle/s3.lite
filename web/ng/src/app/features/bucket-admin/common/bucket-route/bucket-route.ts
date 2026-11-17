import { Signal, inject } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { ActivatedRoute, ParamMap } from '@angular/router';
import { combineLatest, map } from 'rxjs';

const BUCKET_PARAM = 'bucket';

/** The route and all its ancestors, nearest first. */
function routeChain(route: ActivatedRoute): ActivatedRoute[] {
  const chain: ActivatedRoute[] = [];
  for (let r: ActivatedRoute | null = route; r; r = r.parent) {
    chain.push(r);
  }
  return chain;
}

function firstBucket(maps: readonly ParamMap[]): string {
  return maps.find((m) => m.has(BUCKET_PARAM))?.get(BUCKET_PARAM) ?? '';
}

/**
 * Name of the bucket of the enclosing `buckets/:bucket` route. Works without
 * `paramsInheritanceStrategy: 'always'` by looking through the parent route chain.
 * Call in an injection context (field initializer).
 */
export function injectBucketName(): Signal<string> {
  const chain = routeChain(inject(ActivatedRoute));
  const initialValue = firstBucket(chain.map((r) => r.snapshot.paramMap));
  return toSignal(
    combineLatest(chain.map((r) => r.paramMap)).pipe(map(firstBucket)),
    { initialValue },
  );
}
