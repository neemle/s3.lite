import { Injectable, inject, signal } from '@angular/core';
import { BrowserStorage, STORAGE_KEYS } from '../storage/browser-storage';

/** UI state of the shell: sidebar visibility, persisted per browser. */
@Injectable({ providedIn: 'root' })
export class LayoutState {
  private readonly storage = inject(BrowserStorage);
  private readonly openState = signal(
    this.storage.get('local', STORAGE_KEYS.sidebarOpen) !== 'false',
  );

  readonly sidebarOpen = this.openState.asReadonly();

  toggleSidebar(): void {
    this.openState.update((open) => !open);
    this.storage.set(
      'local',
      STORAGE_KEYS.sidebarOpen,
      String(this.openState()),
    );
  }
}
