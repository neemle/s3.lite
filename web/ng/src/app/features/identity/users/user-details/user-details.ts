import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  input,
  untracked,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { MatTab, MatTabContent, MatTabGroup } from '@angular/material/tabs';
import { MatTooltip } from '@angular/material/tooltip';
import { Router, RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { LoggedInUser } from '../../common/logged-in-user';
import { NameTable } from '../../common/name-table/name-table';
import { selectNames } from '../../common/selection-dialog/selection-opener';
import { IdentityPermissions } from '../../identity-permissions';
import { IdentityDirectory } from '../../state/identity-directory';
import { UserDetailStore } from '../../state/user-detail.store';
import { UserListStore } from '../../state/user-list.store';
import {
  ChangePasswordData,
  ChangePasswordDialog,
} from '../change-password-dialog/change-password-dialog';
import { openUserDelete } from '../user-delete-dialog/user-delete-opener';
import { UserAccounts } from '../user-accounts/user-accounts';

/** `/identity/users/:user`: status, groups, policies and access keys of one user. */
@Component({
  selector: 'app-user-details',
  imports: [
    ErrorBanner,
    MatButton,
    MatIcon,
    MatIconButton,
    MatSlideToggle,
    MatTab,
    MatTabContent,
    MatTabGroup,
    MatTooltip,
    NameTable,
    PageHeader,
    RouterLink,
    UserAccounts,
  ],
  providers: [UserDetailStore],
  templateUrl: './user-details.html',
  styleUrl: './user-details.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class UserDetails {
  /** The `:user` route parameter (component input binding). */
  readonly user = input.required<string>();

  protected readonly store = inject(UserDetailStore);
  protected readonly permissions = inject(IdentityPermissions);
  private readonly list = inject(UserListStore);
  private readonly directory = inject(IdentityDirectory);
  private readonly loggedIn = inject(LoggedInUser);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly notify = inject(NotificationService);

  protected readonly isSelf = computed(() => this.loggedIn.is(this.user()));
  protected readonly canToggle = computed(() =>
    this.permissions.canToggleUser(this.store.enabled()),
  );

  constructor() {
    effect(() => {
      const name = this.user();
      untracked(() => void this.store.load(name));
    });
  }

  protected async toggle(enabled: boolean): Promise<void> {
    try {
      await this.store.setEnabled(this.user(), enabled);
    } catch (failure) {
      this.notify.error(failure);
      void this.store.load(this.user());
    }
  }

  protected async editGroups(): Promise<void> {
    const name = this.user();
    await selectNames(this.dialog, {
      title: 'Set Groups',
      subjectLabel: 'Selected User',
      subject: name,
      itemsLabel: 'Search groups',
      emptyText: 'No Groups Available',
      initial: this.store.groups(),
      minimum: 0,
      load: () => this.directory.groupNames(),
      save: (groups) => this.store.setGroups(name, groups),
    });
  }

  protected async editPolicies(): Promise<void> {
    const name = this.user();
    await selectNames(this.dialog, {
      title: 'Set Policies',
      subjectLabel: 'Selected User',
      subject: name,
      itemsLabel: 'Search policies',
      emptyText: 'No Policies Available',
      initial: this.store.policies(),
      minimum: 0,
      load: () => this.directory.policyNames(),
      save: (policies) => this.store.setPolicies(name, policies),
    });
  }

  protected changePassword(): void {
    const name = this.user();
    const data: ChangePasswordData = {
      user: name,
      save: (secretKey) => this.store.changePassword(name, secretKey),
    };
    this.dialog
      .open<ChangePasswordDialog, ChangePasswordData, boolean>(
        ChangePasswordDialog,
        { data, width: '460px' },
      )
      .afterClosed()
      .subscribe(
        (done) => done && this.notify.info(`Password of user ${name} updated`),
      );
  }

  protected async remove(): Promise<void> {
    if (await openUserDelete(this.dialog, this.list, [this.user()])) {
      this.notify.info(`User ${this.user()} deleted`);
      await this.router.navigate(['/identity/users']);
    }
  }
}
