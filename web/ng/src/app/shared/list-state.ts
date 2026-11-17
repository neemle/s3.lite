import { Signal, signal } from '@angular/core';
import { ApiFailure, toApiFailure } from '../core/http/api-failure';

/** Server-state of one list: items, loading flag and the last failure. */
export interface ListState<T> {
  readonly items: Signal<readonly T[]>;
  readonly loading: Signal<boolean>;
  readonly error: Signal<ApiFailure | null>;
  /** Runs the fetch; a result that arrives after a newer load started is dropped. */
  load(fetch: () => Promise<readonly T[]>): Promise<void>;
  clear(): void;
}

export function listState<T>(): ListState<T> {
  const items = signal<readonly T[]>([]);
  const loading = signal(false);
  const error = signal<ApiFailure | null>(null);
  let generation = 0;

  async function load(fetch: () => Promise<readonly T[]>): Promise<void> {
    const mine = ++generation;
    loading.set(true);
    error.set(null);
    try {
      const result = await fetch();
      if (mine === generation) {
        items.set(result);
      }
    } catch (failure) {
      if (mine === generation) {
        items.set([]);
        error.set(toApiFailure(failure));
      }
    } finally {
      if (mine === generation) {
        loading.set(false);
      }
    }
  }

  function clear(): void {
    generation++;
    items.set([]);
    error.set(null);
    loading.set(false);
  }

  return {
    items: items.asReadonly(),
    loading: loading.asReadonly(),
    error: error.asReadonly(),
    load,
    clear,
  };
}
