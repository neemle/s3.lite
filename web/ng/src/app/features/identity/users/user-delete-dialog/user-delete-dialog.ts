import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatProgressBar } from '@angular/material/progress-bar';
import { UserServiceAccountItem } from '../../../../api/models/user-service-account-item';
import { UserServiceAccountSummary } from '../../../../api/models/user-service-account-summary';
import { NotificationService } from '../../../../core/layout/notification.service';
import { LoggedInUser } from '../../common/logged-in-user';
import { plural } from '../../common/names';

export interface UserDeleteData {
  readonly users: readonly string[];
  readonly checkAccounts: () => Promise<UserServiceAccountSummary>;
  readonly remove: () => Promise<void>;
}

/** Delete confirmation that warns about the access keys which go away with the users. */
@Component({
  selector: 'app-user-delete-dialog',
  imports: [
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatProgressBar,
  ],
  templateUrl: './user-delete-dialog.html',
  styleUrl: './user-delete-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class UserDeleteDialog implements OnInit {
  protected readonly data = inject<UserDeleteData>(MAT_DIALOG_DATA);
  private readonly ref = inject(MatDialogRef<UserDeleteDialog, boolean>);
  private readonly notify = inject(NotificationService);
  private readonly loggedIn = inject(LoggedInUser);

  protected readonly checking = signal(true);
  protected readonly deleting = signal(false);
  protected readonly withKeys = signal<readonly UserServiceAccountItem[]>([]);
  protected readonly title = `Delete ${plural(this.data.users.length, 'User')}`;
  protected readonly blocked = computed(() =>
    this.data.users.find((u) => this.loggedIn.is(u)),
  );

  async ngOnInit(): Promise<void> {
    try {
      const summary = await this.data.checkAccounts();
      this.withKeys.set(summary.userServiceAccountList ?? []);
    } catch (failure) {
      this.notify.error(failure);
    } finally {
      this.checking.set(false);
    }
  }

  protected async confirm(): Promise<void> {
    this.deleting.set(true);
    try {
      await this.data.remove();
      this.ref.close(true);
    } catch (failure) {
      this.notify.error(failure);
      this.deleting.set(false);
    }
  }
}
