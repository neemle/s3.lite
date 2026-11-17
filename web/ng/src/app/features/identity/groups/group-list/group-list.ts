import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTooltip } from '@angular/material/tooltip';
import { Router } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { confirmAction } from '../../common/confirm-dialog/confirm-opener';
import { NameTable } from '../../common/name-table/name-table';
import { plural } from '../../common/names';
import { selectNames } from '../../common/selection-dialog/selection-opener';
import { IdentityPermissions } from '../../identity-permissions';
import { GroupListStore } from '../../state/group-list.store';
import { IdentityDirectory } from '../../state/identity-directory';

/** `/identity/groups`: searchable group list with bulk policy assignment and bulk delete. */
@Component({
  selector: 'app-group-list',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatIcon,
    MatTooltip,
    NameTable,
    PageHeader,
  ],
  templateUrl: './group-list.html',
  styleUrl: './group-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class GroupList implements OnInit {
  protected readonly store = inject(GroupListStore);
  protected readonly permissions = inject(IdentityPermissions);
  private readonly directory = inject(IdentityDirectory);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly notify = inject(NotificationService);

  protected readonly checked = signal<readonly string[]>([]);
  protected readonly none = computed(() => this.checked().length === 0);

  ngOnInit(): void {
    if (this.permissions.canListGroups()) {
      void this.store.load();
    }
  }

  protected create(): void {
    void this.router.navigate(['/identity/groups/add']);
  }

  protected async assignPolicy(): Promise<void> {
    const groups = this.checked();
    const saved = await selectNames(this.dialog, {
      title: 'Set Policies',
      subjectLabel: 'Selected Groups',
      subject: groups.join(', '),
      itemsLabel: 'Search policies',
      emptyText: 'No Policies Available',
      initial: [],
      minimum: 0,
      load: () => this.directory.policyNames(),
      save: (policies) => this.store.setPolicies(groups, policies),
    });
    if (saved) {
      this.notify.info('Policies updated');
    }
  }

  protected async remove(): Promise<void> {
    const groups = this.checked();
    const done = await confirmAction(this.dialog, {
      title: `Delete ${plural(groups.length, 'Group')}`,
      message: 'Are you sure you want to delete the following groups?',
      items: groups,
      action: () => this.store.remove(groups),
    });
    if (done) {
      this.notify.info(`Deleted ${plural(groups.length, 'group')}`);
      this.checked.set([]);
    }
  }
}
