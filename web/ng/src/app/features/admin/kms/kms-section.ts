import { Signal, signal } from '@angular/core';
import { ApiFailure, toApiFailure } from '../../../core/http/api-failure';

/** Server state of one independently loaded value: data, loading flag and last failure. */
export interface Section<T> {
  readonly value: Signal<T | null>;
  readonly loading: Signal<boolean>;
  readonly error: Signal<ApiFailure | null>;
  load(fetch: () => Promise<T>): Promise<void>;
}

export function section<T>(): Section<T> {
  const value = signal<T | null>(null);
  const loading = signal(false);
  const error = signal<ApiFailure | null>(null);

  async function load(fetch: () => Promise<T>): Promise<void> {
    loading.set(true);
    error.set(null);
    try {
      value.set(await fetch());
    } catch (failure) {
      value.set(null);
      error.set(toApiFailure(failure));
    } finally {
      loading.set(false);
    }
  }

  return {
    value: value.asReadonly(),
    loading: loading.asReadonly(),
    error: error.asReadonly(),
    load,
  };
}
