import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatFormField, MatHint, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatProgressBar } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { PickerList } from '../../common/picker-list/picker-list';
import { IdentityPermissions } from '../../identity-permissions';
import { IdentityDirectory } from '../../state/identity-directory';
import { UserListStore } from '../../state/user-list.store';
import { MIN_PASSWORD_LENGTH } from '../change-password-dialog/change-password-dialog';

/** `/identity/users/add`: create a user with initial groups and policies. */
@Component({
  selector: 'app-user-add',
  imports: [
    ErrorBanner,
    FormsModule,
    MatButton,
    MatFormField,
    MatHint,
    MatIcon,
    MatInput,
    MatLabel,
    MatProgressBar,
    PageHeader,
    PickerList,
    RouterLink,
  ],
  templateUrl: './user-add.html',
  styleUrl: './user-add.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class UserAdd {
  protected readonly permissions = inject(IdentityPermissions);
  private readonly directory = inject(IdentityDirectory);
  private readonly store = inject(UserListStore);
  private readonly router = inject(Router);
  private readonly notify = inject(NotificationService);

  protected readonly loadGroups = () => this.directory.groupNames();
  protected readonly loadPolicies = () => this.directory.policyNames();
  protected readonly accessKey = signal('');
  protected readonly secretKey = signal('');
  protected readonly groups = signal<readonly string[]>([]);
  protected readonly policies = signal<readonly string[]>([]);
  protected readonly saving = signal(false);
  protected readonly valid = computed(
    () =>
      this.accessKey().trim() !== '' &&
      this.secretKey().length >= MIN_PASSWORD_LENGTH,
  );

  protected clear(): void {
    this.accessKey.set('');
    this.secretKey.set('');
    this.groups.set([]);
    this.policies.set([]);
  }

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.store.add({
        accessKey: this.accessKey().trim(),
        secretKey: this.secretKey(),
        groups: [...this.groups()],
        policies: [...this.policies()],
      });
      this.notify.info(`User ${this.accessKey().trim()} created`);
      await this.router.navigate(['/identity/users']);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
