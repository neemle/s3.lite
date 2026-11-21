import { ChangeDetectionStrategy, Component, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Router } from '@angular/router';
import { AccessService } from '../core/access.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { S3Service } from '../core/s3.service';
import { DEFAULT_REGION, SessionService } from '../core/session.service';
import { Appearance } from '../shared/appearance';
import { Icon } from '../shared/icon';
import { Brand } from '../shell/brand';

/** Where a person signs in, with the access key and the secret key they were given. */
@Component({
  selector: 'app-login',
  imports: [Appearance, Brand, FormsModule, Icon, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    :host { display: grid; min-height: 100dvh; grid-template-rows: auto 1fr; }
    header { display: flex; align-items: center; justify-content: space-between; padding: var(--s4) var(--s5); }
    main { display: grid; place-items: center; padding: var(--s5) var(--s4) var(--s7); }
    form { width: min(24rem, 100%); display: grid; gap: var(--s4); }
    h1 { font-size: var(--fs-2xl); }
    details summary { cursor: pointer; color: var(--text-2); font-weight: 500; }
    details[open] summary { margin-bottom: var(--s3); }
    details .stack { gap: var(--s3); }
  `,
  template: `
    <header>
      <app-brand />
      <app-appearance />
    </header>
    <main>
      <form class="card" (ngSubmit)="submit()">
        <div class="stack tight">
          <h1>{{ 'login.title' | t }}</h1>
          <p class="muted">{{ 'login.subtitle' | t }}</p>
        </div>
        <div class="field">
          <label for="access-key">{{ 'login.accessKey' | t }}</label>
          <input id="access-key" name="accessKey" class="input" [(ngModel)]="accessKey" autocomplete="username" autocapitalize="off" spellcheck="false" required autofocus />
        </div>
        <div class="field">
          <label for="secret-key">{{ 'login.secretKey' | t }}</label>
          <input id="secret-key" name="secretKey" type="password" class="input" [(ngModel)]="secretKey" autocomplete="current-password" required />
        </div>
        <details>
          <summary>{{ 'login.server' | t }}</summary>
          <div class="stack">
            <div class="field">
              <label for="endpoint">{{ 'login.server' | t }}</label>
              <input id="endpoint" name="endpoint" class="input mono" [(ngModel)]="endpoint" placeholder="https://s3.example.com" autocomplete="off" />
              <span class="hint">{{ 'login.serverHint' | t }}</span>
            </div>
            <div class="field">
              <label for="region">{{ 'login.region' | t }}</label>
              <input id="region" name="region" class="input" [(ngModel)]="region" autocomplete="off" />
            </div>
          </div>
        </details>
        @if (error()) {
          <p class="alert bad" role="alert"><app-icon name="alert" [size]="18" /><span>{{ error() }}</span></p>
        }
        <button class="btn primary" type="submit" [disabled]="busy() || !accessKey || !secretKey">
          @if (busy()) {
            <span class="spinner"></span>
          }
          {{ 'login.signIn' | t }}
        </button>
      </form>
    </main>
  `,
})
export class Login {
  private readonly session = inject(SessionService);
  private readonly access = inject(AccessService);
  private readonly s3 = inject(S3Service);
  private readonly router = inject(Router);
  private readonly i18n = inject(I18n);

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
      await this.access.probe();
      await this.router.navigateByUrl('/');
    } catch (error) {
      this.session.signOut();
      const status = (error as { status?: number }).status;
      this.error.set(status === 403 || status === 401 ? this.i18n.t('login.failed') : error instanceof Error ? error.message : String(error));
    } finally {
      this.busy.set(false);
    }
  }
}
