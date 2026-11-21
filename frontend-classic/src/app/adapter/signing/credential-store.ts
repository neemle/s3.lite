// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors. Derived from the signing code of the s3.lite console in frontend/.
import { Injectable, computed, signal } from '@angular/core';
import { Credentials } from './sigv4';

/** Who is signed in and where the server is. */
export interface Session extends Credentials {
  /** The origin of the S3 API and of `/api/v1`; empty is the origin the console was loaded from. */
  endpoint: string;
  region: string;
}

export const DEFAULT_REGION = 'us-east-1';
/** Not the key of the console in frontend/: both consoles are served from one origin and must not share a login. */
export const STORAGE_KEY = 's3lite-console-classic-session';

function load(): Session | null {
  try {
    const text = sessionStorage.getItem(STORAGE_KEY);
    const value = text ? (JSON.parse(text) as Partial<Session>) : null;
    return value?.accessKey && value.secretKey ? ({ endpoint: '', region: DEFAULT_REGION, ...value } as Session) : null;
  } catch {
    return null;
  }
}

/**
 * The credentials of the signed in user. They live in the session storage of the tab: they go away with the tab and are
 * never sent anywhere but as a signature.
 */
@Injectable({ providedIn: 'root' })
export class CredentialStore {
  private readonly state = signal<Session | null>(load());

  readonly session = this.state.asReadonly();
  readonly signedIn = computed(() => this.state() !== null);
  readonly accessKey = computed(() => this.state()?.accessKey ?? '');

  signIn(session: Session): void {
    this.state.set(session);
    try {
      sessionStorage.setItem(STORAGE_KEY, JSON.stringify(session));
    } catch {
      // The storage can be blocked: the session then lasts until the page is reloaded.
    }
  }

  signOut(): void {
    this.state.set(null);
    try {
      sessionStorage.removeItem(STORAGE_KEY);
    } catch {
      // Nothing was stored.
    }
  }

  /** The base URL of the server. */
  origin(): string {
    return this.state()?.endpoint || window.location.origin;
  }
}
