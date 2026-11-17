import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  inject,
  input,
  signal,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatCheckbox } from '@angular/material/checkbox';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import {
  MatCell,
  MatCellDef,
  MatColumnDef,
  MatHeaderCell,
  MatHeaderCellDef,
  MatHeaderRow,
  MatHeaderRowDef,
  MatRow,
  MatRowDef,
  MatTable,
} from '@angular/material/table';
import { MatTooltip } from '@angular/material/tooltip';
import { RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { confirmAction } from '../../common/confirm-dialog/confirm-opener';
import { plural } from '../../common/names';
import { IdentityPermissions } from '../../identity-permissions';
import { UserAccountsStore } from '../../state/user-accounts.store';

/** Access keys (service accounts) owned by one user: list, create link and delete. */
@Component({
  selector: 'app-user-accounts',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatCell,
    MatCellDef,
    MatCheckbox,
    MatColumnDef,
    MatHeaderCell,
    MatHeaderCellDef,
    MatHeaderRow,
    MatHeaderRowDef,
    MatIcon,
    MatIconButton,
    MatRow,
    MatRowDef,
    MatTable,
    MatTooltip,
    RouterLink,
  ],
  providers: [UserAccountsStore],
  templateUrl: './user-accounts.html',
  styleUrl: './user-accounts.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class UserAccounts implements OnInit {
  readonly user = input.required<string>();
  readonly hasPolicy = input(false);

  protected readonly store = inject(UserAccountsStore);
  protected readonly permissions = inject(IdentityPermissions);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);

  protected readonly columns = [
    'select',
    'accessKey',
    'name',
    'status',
    'expiration',
    'actions',
  ];
  protected readonly checked = signal<readonly string[]>([]);
  protected readonly none = computed(() => this.checked().length === 0);

  ngOnInit(): void {
    void this.store.load(this.user());
  }

  protected isChecked(key: string | undefined): boolean {
    return this.checked().includes(key ?? '');
  }

  protected toggle(key: string | undefined, on: boolean): void {
    const rest = this.checked().filter((k) => k !== key);
    this.checked.set(on && key ? [...rest, key] : rest);
  }

  protected removeChecked(): Promise<void> {
    return this.remove(this.checked());
  }

  protected async remove(keys: readonly string[]): Promise<void> {
    const done = await confirmAction(this.dialog, {
      title: `Delete ${plural(keys.length, 'Access Key')}`,
      message: 'Are you sure you want to delete the following access keys?',
      items: keys,
      action: () => this.store.remove(keys),
    });
    if (done) {
      this.notify.info('Access Keys deleted successfully.');
      this.checked.set([]);
      await this.store.load(this.user());
    }
  }
}
