import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { AccessPermissions } from '../../common/access-permissions';
import { AccountStore } from '../account.store';
import { passwordError } from './password-rules';

/** Own account: who is signed in, change of the own password, link to the access keys. */
@Component({
  selector: 'app-account-page',
  imports: [
    ErrorBanner,
    FormsModule,
    MatButton,
    MatFormField,
    MatIcon,
    MatInput,
    MatLabel,
    PageHeader,
    RouterLink,
  ],
  templateUrl: './account-page.html',
  styleUrl: './account-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccountPage {
  private readonly store = inject(AccountStore);
  private readonly notify = inject(NotificationService);
  protected readonly access = inject(AccessPermissions);

  protected readonly user = this.store.userName();
  protected readonly current = signal('');
  protected readonly replacement = signal('');
  protected readonly confirmation = signal('');
  protected readonly saving = signal(false);
  protected readonly problem = computed(() =>
    passwordError(this.replacement(), this.confirmation()),
  );
  protected readonly canSubmit = computed(
    () =>
      this.access.canChangePassword() &&
      this.current() !== '' &&
      this.replacement() !== '' &&
      this.problem() === null &&
      !this.saving(),
  );

  protected async change(): Promise<void> {
    if (!this.canSubmit()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.store.changePassword(this.current(), this.replacement());
      this.notify.info('Successfully updated the password.');
    } catch (failure) {
      this.notify.error(failure);
    } finally {
      this.current.set('');
      this.replacement.set('');
      this.confirmation.set('');
      this.saving.set(false);
    }
  }
}
