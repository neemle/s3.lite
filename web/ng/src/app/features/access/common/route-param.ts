import { Signal, inject } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { ActivatedRoute } from '@angular/router';
import { map } from 'rxjs';

/** Decoded value of a route parameter as a signal. Call in an injection context. */
export function injectRouteParam(name: string): Signal<string> {
  const route = inject(ActivatedRoute);
  return toSignal(route.paramMap.pipe(map((p) => p.get(name) ?? '')), {
    initialValue: route.snapshot.paramMap.get(name) ?? '',
  });
}
