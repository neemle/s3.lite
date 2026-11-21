import { Injectable, signal } from '@angular/core';

export interface ConfirmOptions {
  title: string;
  message?: string;
  confirm: string;
  cancel: string;
  /** The action cannot be undone: the button is red. */
  danger?: boolean;
  /** The user has to type this text before the button works (for what cannot be undone and is big). */
  typeToConfirm?: string;
  typeToConfirmLabel?: string;
}

export interface PromptOptions {
  title: string;
  label: string;
  confirm: string;
  cancel: string;
  message?: string;
  hint?: string;
  initial?: string;
  placeholder?: string;
  /** The reason a value is not acceptable, or null. */
  validate?: (value: string) => string | null;
}

export type DialogRequest =
  | ({ kind: 'confirm'; resolve: (answer: boolean) => void } & ConfirmOptions)
  | ({ kind: 'prompt'; resolve: (answer: string | null) => void } & PromptOptions);

/**
 * Questions for the user, asked in a window of the console instead of the dialogs of the browser: a confirmation, and a
 * question with a text for an answer. The host component shows the one that is current.
 */
@Injectable({ providedIn: 'root' })
export class DialogService {
  private readonly queue = signal<DialogRequest[]>([]);
  readonly current = () => this.queue()[0] ?? null;

  confirm(options: ConfirmOptions): Promise<boolean> {
    return new Promise((resolve) => this.queue.update((list) => [...list, { kind: 'confirm', ...options, resolve }]));
  }

  prompt(options: PromptOptions): Promise<string | null> {
    return new Promise((resolve) => this.queue.update((list) => [...list, { kind: 'prompt', ...options, resolve }]));
  }

  /** The host calls this when the user answered the current question. */
  settle(answer: boolean | string | null): void {
    const request = this.queue()[0];
    if (!request) {
      return;
    }
    this.queue.update((list) => list.slice(1));
    if (request.kind === 'confirm') {
      request.resolve(answer === true);
    } else {
      request.resolve(typeof answer === 'string' ? answer : null);
    }
  }
}
