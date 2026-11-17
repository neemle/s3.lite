import {
  ChangeDetectionStrategy,
  Component,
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
import { confirmAction } from '../../common/confirm-dialog/confirm-opener';
import { NameTable } from '../../common/name-table/name-table';
import { selectNames } from '../../common/selection-dialog/selection-opener';
import { IdentityPermissions } from '../../identity-permissions';
import { GroupDetailStore } from '../../state/group-detail.store';
import { IdentityDirectory } from '../../state/identity-directory';

/** `/identity/groups/:group`: status, members and policies of one group. */
@Component({
  selector: 'app-group-details',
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
  ],
  providers: [GroupDetailStore],
  templateUrl: './group-details.html',
  styleUrl: './group-details.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class GroupDetails {
  /** The `:group` route parameter (component input binding). */
  readonly group = input.required<string>();

  protected readonly store = inject(GroupDetailStore);
  protected readonly permissions = inject(IdentityPermissions);
  private readonly directory = inject(IdentityDirectory);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly notify = inject(NotificationService);

  constructor() {
    effect(() => {
      const name = this.group();
      untracked(() => {
        if (this.permissions.canGetGroup()) {
          void this.store.load(name);
        }
      });
    });
  }

  protected async toggle(enabled: boolean): Promise<void> {
    try {
      await this.store.setEnabled(this.group(), enabled);
    } catch (failure) {
      this.notify.error(failure);
      void this.store.load(this.group());
    }
  }

  protected async editMembers(): Promise<void> {
    const name = this.group();
    await selectNames(this.dialog, {
      title: this.store.members().length > 0 ? 'Edit Members' : 'Add Members',
      subjectLabel: 'Selected Group',
      subject: name,
      itemsLabel: 'Search users',
      emptyText: 'No Users Available',
      initial: this.store.members(),
      minimum: 0,
      load: () => this.directory.userNames(),
      save: (members) => this.store.setMembers(name, members),
    });
  }

  protected async editPolicies(): Promise<void> {
    const name = this.group();
    await selectNames(this.dialog, {
      title: 'Set Policies',
      subjectLabel: 'Selected Group',
      subject: name,
      itemsLabel: 'Search policies',
      emptyText: 'No Policies Available',
      initial: this.store.policies(),
      minimum: 0,
      load: () => this.directory.policyNames(),
      save: (policies) => this.store.setPolicies(name, policies),
    });
  }

  protected async remove(): Promise<void> {
    const name = this.group();
    const done = await confirmAction(this.dialog, {
      title: 'Delete Group',
      message: 'Are you sure you want to delete the following group?',
      items: [name],
      action: () => this.store.remove(name),
    });
    if (done) {
      this.notify.info(`Group ${name} deleted`);
      await this.router.navigate(['/identity/groups']);
    }
  }
}
