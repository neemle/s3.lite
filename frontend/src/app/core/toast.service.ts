import { Injectable, signal } from '@angular/core';

export interface Toast {
  id: number;
  kind: 'info' | 'success' | 'error';
  text: string;
}

const LIFETIME_MS = 6000;
const ERROR_LIFETIME_MS = 10000;

/** Short messages that fade away: what was done, or why a call failed. */
@Injectable({ providedIn: 'root' })
export class ToastService {
  private next = 1;
  readonly toasts = signal<Toast[]>([]);

  show(kind: Toast['kind'], text: string): void {
    const id = this.next++;
    this.toasts.update((list) => [...list, { id, kind, text }]);
    setTimeout(() => this.dismiss(id), kind === 'error' ? ERROR_LIFETIME_MS : LIFETIME_MS);
  }

  info(text: string): void {
    this.show('info', text);
  }

  success(text: string): void {
    this.show('success', text);
  }

  /** Shows the reason of a failure, whatever was thrown. */
  error(error: unknown): void {
    this.show('error', error instanceof Error ? error.message : String(error));
  }

  dismiss(id: number): void {
    this.toasts.update((list) => list.filter((toast) => toast.id !== id));
  }
}
