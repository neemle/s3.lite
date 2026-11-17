import { computed, signal } from '@angular/core';
import { PageEvent } from '@angular/material/paginator';

export const PAGE_SIZES: readonly number[] = [10, 25, 50];

/** Client-side paging of an already filtered list. */
export function createPager<T>(source: () => readonly T[]) {
  const index = signal(0);
  const size = signal(PAGE_SIZES[0]);
  const rows = computed(() => {
    const start = index() * size();
    return source().slice(start, start + size());
  });
  return {
    index: index.asReadonly(),
    size: size.asReadonly(),
    rows,
    reset: () => index.set(0),
    change: (event: PageEvent): void => {
      index.set(event.pageIndex);
      size.set(event.pageSize);
    },
  };
}

export type Pager<T> = ReturnType<typeof createPager<T>>;
