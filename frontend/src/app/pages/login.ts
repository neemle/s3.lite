import { ChangeDetectionStrategy, Component, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Router } from '@angular/router';
import { S3Service } from '../core/s3.service';
import { DEFAULT_REGION, SessionService } from '../core/session.service';

@Component({
  selector: 'app-login',
  imports: [FormsModule],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <main class="login">
      <form class="card" (ngSubmit)="submit()">
        <h1>s3.lite console</h1>
        <p class="muted">Sign in with an access key and a secret key.</p>
        <label class="field">
          <span>Access key</span>
          <input name="accessKey" [(ngModel)]="accessKey" autocomplete="username" required autofocus />
        </label>
        <label class="field">
          <span>Secret key</span>
          <input name="secretKey" type="password" [(ngModel)]="secretKey" autocomplete="current-password" required />
        </label>
        <details>
          <summary class="muted">Server</summary>
          <label class="field">
            <span>Endpoint (empty: the server that served this page)</span>
            <input name="endpoint" [(ngModel)]="endpoint" placeholder="https://s3.example.com" />
          </label>
          <label class="field">
            <span>Region</span>
            <input name="region" [(ngModel)]="region" />
          </label>
        </details>
        @if (error()) {
          <p class="bad" role="alert">{{ error() }}</p>
        }
        <button class="btn primary" type="submit" [disabled]="busy() || !accessKey || !secretKey">
          @if (busy()) { <span class="spinner"></span> } Sign in
        </button>
      </form>
    </main>
  `,
  styles: `
    .login { min-height: 100%; display: grid; place-items: center; padding: 16px; }
    form { width: min(380px, 100%); margin: 0; }
    details { margin-bottom: 12px; }
  `,
})
export class Login {
  private readonly session = inject(SessionService);
  private readonly s3 = inject(S3Service);
  private readonly router = inject(Router);

  protected accessKey = '';
  protected secretKey = '';
  protected endpoint = '';
  protected region = DEFAULT_REGION;
  protected readonly busy = signal(false);
  protected readonly error = signal('');

  protected async submit(): Promise<void> {
    this.busy.set(true);
    this.error.set('');
    this.session.signIn({ accessKey: this.accessKey.trim(), secretKey: this.secretKey, endpoint: this.endpoint.trim().replace(/\/+$/, ''), region: this.region.trim() || DEFAULT_REGION });
    try {
      // The keys are checked by the first call that needs them.
      await this.s3.listBuckets();
      await this.router.navigateByUrl('/');
    } catch (error) {
      this.session.signOut();
      this.error.set(error instanceof Error ? error.message : String(error));
    } finally {
      this.busy.set(false);
    }
  }
}
