import { Signal, inject } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { ActivatedRoute, ParamMap } from '@angular/router';
import { combineLatest, distinctUntilChanged, map } from 'rxjs';
import { EMPTY_REF, ObjectRef } from '../object-details.types';

function bucketFrom(chain: readonly ParamMap[], query: ParamMap): string {
  const fromRoutes = [...chain]
    .reverse()
    .find((params) => params.has('bucket'));
  return fromRoutes?.get('bucket') ?? query.get('bucket') ?? '';
}

function toRef(maps: readonly ParamMap[]): ObjectRef {
  const query = maps[maps.length - 1];
  return {
    bucket: bucketFrom(maps.slice(0, -1), query),
    key: query.get('key') ?? '',
    versionId: query.get('versionId') ?? '',
  };
}

function sameRef(a: ObjectRef, b: ObjectRef): boolean {
  return (
    a.bucket === b.bucket && a.key === b.key && a.versionId === b.versionId
  );
}

/**
 * The object the panel is about: `bucket` from the nearest route ancestor that declares it,
 * `key` and `versionId` from the query string. Call in an injection context.
 */
export function injectObjectRef(): Signal<ObjectRef> {
  const route = inject(ActivatedRoute);
  const sources = [
    ...route.pathFromRoot.map((r) => r.paramMap),
    route.queryParamMap,
  ];
  const ref$ = combineLatest(sources).pipe(
    map(toRef),
    distinctUntilChanged(sameRef),
  );
  return toSignal(ref$, { initialValue: EMPTY_REF });
}
