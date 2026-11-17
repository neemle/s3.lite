import { Injectable, inject } from '@angular/core';
import { LoginRequest } from '../../api/models/login-request';
import { AuthService } from '../../api/services/auth.service';
import { BrowserStorage, STORAGE_KEYS } from '../storage/browser-storage';
import { SessionStore } from './session-store';

const SESSION_COOKIES = ['token', 'idp-refresh-token'];

/** Login, OIDC completion and logout. The session itself is held by SessionStore. */
@Injectable({ providedIn: 'root' })
export class Authenticator {
  private readonly auth = inject(AuthService);
  private readonly session = inject(SessionStore);
  private readonly storage = inject(BrowserStorage);

  async login(request: LoginRequest): Promise<void> {
    await this.auth.login({ body: request });
    this.storage.set(
      'local',
      STORAGE_KEYS.userLoggedIn,
      request.accessKey ?? '',
    );
    this.session.invalidate();
  }

  async completeOauth(code: string, state: string): Promise<void> {
    await this.auth.loginOauth2Auth({ body: { code, state } });
    this.storage.set('session', STORAGE_KEYS.authState, state);
    this.session.invalidate();
  }

  /** Always ends with a clean client, even when the server call fails. */
  async logout(): Promise<void> {
    const state =
      this.storage.get('session', STORAGE_KEYS.authState) ?? undefined;
    try {
      await this.auth.logout({ body: { state } });
    } catch (error) {
      console.error(error);
    } finally {
      this.clearClient();
    }
  }

  private clearClient(): void {
    this.session.expire();
    this.storage.remove('local', STORAGE_KEYS.userLoggedIn);
    this.storage.remove('session', STORAGE_KEYS.redirectPath);
    this.storage.remove('session', STORAGE_KEYS.authState);
    SESSION_COOKIES.forEach(
      (name) => (document.cookie = `${name}=; Max-Age=0; path=/`),
    );
  }
}
