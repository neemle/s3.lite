import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatProgressSpinner } from '@angular/material/progress-spinner';
import { LoginDetails } from '../../api/models/login-details';
import { AuthService } from '../../api/services/auth.service';
import { NotificationService } from '../../core/layout/notification.service';
import { LoginForm } from '../../features/auth/login-form/login-form';
import { AuthWrapper } from '../../shared/auth-wrapper/auth-wrapper';

const FORM_STRATEGIES: LoginDetails['loginStrategy'][] = ['form', 'redirect'];

/** Public /login page: asks the backend for the login strategy, then shows the matching form. */
@Component({
  selector: 'app-login-page',
  imports: [AuthWrapper, LoginForm, MatButton, MatIcon, MatProgressSpinner],
  templateUrl: './login-page.html',
  styleUrl: './login-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LoginPage implements OnInit {
  private readonly auth = inject(AuthService);
  private readonly notify = inject(NotificationService);

  protected readonly details = signal<LoginDetails | null>(null);
  protected readonly loading = signal(true);
  protected readonly supported = computed(() =>
    FORM_STRATEGIES.includes(this.details()?.loginStrategy),
  );
  protected readonly rules = computed(() =>
    [...(this.details()?.redirectRules ?? [])].sort((a, b) =>
      (a.displayName ?? '').localeCompare(b.displayName ?? ''),
    ),
  );
  protected readonly docsUrl = computed(() =>
    this.details()?.isK8S
      ? 'https://min.io/docs/minio/kubernetes/upstream/index.html?ref=con'
      : 'https://min.io/docs/minio/linux/index.html?ref=con',
  );

  ngOnInit(): void {
    void this.load();
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      this.details.set(await this.auth.loginDetail());
    } catch (error) {
      this.details.set(null);
      this.notify.error(error);
    } finally {
      this.loading.set(false);
    }
  }
}
