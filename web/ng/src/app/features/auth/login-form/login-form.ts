import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  input,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import {
  MatFormField,
  MatLabel,
  MatPrefix,
} from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatMenu, MatMenuItem, MatMenuTrigger } from '@angular/material/menu';
import { MatProgressBar } from '@angular/material/progress-bar';
import { Router } from '@angular/router';
import { LoginRequest } from '../../../api/models/login-request';
import { RedirectRule } from '../../../api/models/redirect-rule';
import { Authenticator } from '../../../core/auth/authenticator';
import { RedirectPath } from '../../../core/auth/redirect-path';
import { NotificationService } from '../../../core/layout/notification.service';
import { SsoSelector } from '../sso-selector/sso-selector';

interface Method {
  readonly label: string;
  readonly sts: boolean;
}

const METHODS: readonly Method[] = [
  { label: 'Use Credentials', sts: false },
  { label: 'Use STS', sts: true },
];

/** Access key / secret (optionally STS) login plus the SSO buttons of the login strategy. */
@Component({
  selector: 'app-login-form',
  imports: [
    FormsModule,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    MatMenu,
    MatMenuItem,
    MatMenuTrigger,
    MatPrefix,
    MatProgressBar,
    SsoSelector,
  ],
  templateUrl: './login-form.html',
  styleUrl: './login-form.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LoginForm {
  readonly rules = input<readonly RedirectRule[]>([]);

  private readonly authenticator = inject(Authenticator);
  private readonly router = inject(Router);
  private readonly redirect = inject(RedirectPath);
  private readonly notify = inject(NotificationService);

  protected readonly accessKey = signal('');
  protected readonly secretKey = signal('');
  protected readonly sts = signal('');
  protected readonly useSts = signal(false);
  protected readonly sending = signal(false);
  private readonly credentialsChosen = signal(false);

  /** With SSO available the credential form stays hidden until a method is picked. */
  protected readonly showCredentials = computed(
    () => this.rules().length === 0 || this.credentialsChosen(),
  );
  protected readonly otherMethods = computed(() =>
    METHODS.filter((m) => this.rules().length > 0 || m.sts !== this.useSts()),
  );
  protected readonly canSubmit = computed(
    () =>
      !this.sending() &&
      !!this.accessKey() &&
      !!this.secretKey() &&
      (!this.useSts() || !!this.sts()),
  );

  protected choose(method: Method): void {
    this.useSts.set(method.sts);
    this.credentialsChosen.set(true);
  }

  protected async submit(): Promise<void> {
    if (!this.canSubmit()) {
      return;
    }
    this.sending.set(true);
    try {
      await this.authenticator.login(this.request());
      await this.router.navigateByUrl(this.redirect.consume());
    } catch (error) {
      this.notify.error(error);
    } finally {
      this.sending.set(false);
    }
  }

  private request(): LoginRequest {
    const base = { accessKey: this.accessKey(), secretKey: this.secretKey() };
    return this.useSts() ? { ...base, sts: this.sts() } : base;
  }
}
