import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatPaginator } from '@angular/material/paginator';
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
import { Policy } from '../../../../api/models/policy';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { confirmAction } from '../../../../shared/confirm-dialog/confirm-dialog-opener';
import { AccessPermissions } from '../../common/access-permissions';
import { PAGE_SIZES, createPager } from '../../common/pager';
import { SearchField } from '../../common/search-field/search-field';
import { PolicyAddDialog } from '../policy-add-dialog/policy-add-dialog';
import { PoliciesStore } from '../policies.store';

/** Policy list: search, create, open and delete. */
@Component({
  selector: 'app-policy-list',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatCell,
    MatCellDef,
    MatColumnDef,
    MatHeaderCell,
    MatHeaderCellDef,
    MatHeaderRow,
    MatHeaderRowDef,
    MatIcon,
    MatIconButton,
    MatPaginator,
    MatRow,
    MatRowDef,
    MatTable,
    MatTooltip,
    PageHeader,
    RouterLink,
    SearchField,
  ],
  templateUrl: './policy-list.html',
  styleUrl: './policy-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PolicyList implements OnInit {
  protected readonly store = inject(PoliciesStore);
  protected readonly access = inject(AccessPermissions);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);

  protected readonly columns = ['name', 'actions'];
  protected readonly pageSizes = PAGE_SIZES;
  protected readonly term = signal('');
  protected readonly matches = computed(() => {
    const needle = this.term().trim().toLowerCase();
    return this.store
      .policies()
      .filter((p) => (p.name ?? '').toLowerCase().includes(needle));
  });
  protected readonly pager = createPager(this.matches);
  protected readonly emptyText = computed(() =>
    this.term() ? 'No policy matches the search.' : 'No policies yet.',
  );

  ngOnInit(): void {
    if (this.access.canListPolicies()) {
      void this.store.load();
    }
  }

  protected search(term: string): void {
    this.term.set(term);
    this.pager.reset();
  }

  protected create(): void {
    this.dialog
      .open<PolicyAddDialog, void, string>(PolicyAddDialog, { width: '640px' })
      .afterClosed()
      .subscribe((name) => name && this.notify.info(`Policy ${name} created`));
  }

  protected async remove(policy: Policy): Promise<void> {
    const name = policy.name ?? '';
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Policy',
      message: `Are you sure you want to delete the policy ${name}?`,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.store.remove(name);
      this.notify.info(`Policy ${name} deleted`);
    } catch (failure) {
      this.notify.error(failure);
    }
  }
}
