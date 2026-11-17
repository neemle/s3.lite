import { Injectable, computed, inject, signal } from '@angular/core';
import { SessionResponse } from '../../api/models/session-response';
import { AuthService } from '../../api/services/auth.service';

export type SessionStatus =
  'idle' | 'loading' | 'authenticated' | 'unauthenticated';

export interface FeatureFlags {
  readonly ldap: boolean;
  readonly kms: boolean;
  readonly objectBrowserOnly: boolean;
  readonly hideMenu: boolean;
}

/** Server state: the result of GET /session. UI state lives elsewhere. */
@Injectable({ providedIn: 'root' })
export class SessionStore {
  private readonly auth = inject(AuthService);
  private readonly sessionState = signal<SessionResponse | null>(null);
  private readonly statusState = signal<SessionStatus>('idle');
  private inflight: Promise<boolean> | null = null;

  readonly session = this.sessionState.asReadonly();
  readonly status = this.statusState.asReadonly();
  readonly loggedIn = computed(() => this.statusState() === 'authenticated');
  readonly permissions = computed(() => this.sessionState()?.permissions ?? {});
  readonly features = computed<FeatureFlags>(() => {
    const list = this.sessionState()?.features ?? [];
    return {
      ldap: list.includes('ldap-idp'),
      kms: list.includes('kms'),
      objectBrowserOnly: list.includes('object-browser-only'),
      hideMenu: list.includes('hide-menu'),
    };
  });

  /** Resolves true when the visitor has a valid session. Concurrent calls share one request. */
  load(force = false): Promise<boolean> {
    if (this.loggedIn() && !force) {
      return Promise.resolve(true);
    }
    this.inflight ??= this.fetch().finally(() => (this.inflight = null));
    return this.inflight;
  }

  /** Forget the cached session so the next guard run re-checks it (after login). */
  invalidate(): void {
    this.sessionState.set(null);
    this.statusState.set('idle');
  }

  /** The server rejected our credentials mid-session. */
  expire(): void {
    this.sessionState.set(null);
    this.statusState.set('unauthenticated');
  }

  private async fetch(): Promise<boolean> {
    this.statusState.set('loading');
    try {
      this.sessionState.set(await this.auth.sessionCheck());
      this.statusState.set('authenticated');
    } catch {
      this.expire();
    }
    return this.loggedIn();
  }
}
