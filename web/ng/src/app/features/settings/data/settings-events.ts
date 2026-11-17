import { Injectable, signal } from '@angular/core';

/** Lets the settings page tell the open section to reload (after an import). */
@Injectable()
export class SettingsEvents {
  private readonly counter = signal(0);
  readonly version = this.counter.asReadonly();

  reload(): void {
    this.counter.update((value) => value + 1);
  }
}
