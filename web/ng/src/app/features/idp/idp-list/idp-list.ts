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
import { MatTableModule } from '@angular/material/table';
import { MatTooltip } from '@angular/material/tooltip';
import { RouterLink } from '@angular/router';
import { IdpServerConfiguration } from '../../../api/models/idp-server-configuration';
import { ApiFailure, toApiFailure } from '../../../core/http/api-failure';
import { NotificationService } from '../../../core/layout/notification.service';
import { PermissionService } from '../../../core/permissions/permission.service';
import { SCOPES } from '../../../core/permissions/scopes';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../shared/page-header/page-header';
import { IdpConfigService } from '../data/idp-config.service';
import {
  IdpConfirmDialog,
  IdpConfirmDialogData,
} from '../idp-confirm-dialog/idp-confirm-dialog';
import {
  ADD_SEGMENT,
  OPENID_BASE,
  idpDetailsUrl,
  idpDisplayName,
  isDefaultIdp,
} from '../idp-paths';

/** OpenID configurations: list, open, create and delete. */
@Component({
  selector: 'app-idp-list',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatIcon,
    MatIconButton,
    MatTableModule,
    MatTooltip,
    PageHeader,
    RouterLink,
  ],
  templateUrl: './idp-list.html',
  styleUrl: './idp-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class IdpList implements OnInit {
  private readonly api = inject(IdpConfigService);
  private readonly dialog = inject(MatDialog);
  private readonly notification = inject(NotificationService);
  private readonly permissions = inject(PermissionService);

  protected readonly columns = ['name', 'type', 'enabled', 'actions'];
  protected readonly addUrl = [OPENID_BASE, ADD_SEGMENT];
  protected readonly rows = signal<readonly IdpServerConfiguration[]>([]);
  protected readonly loading = signal(false);
  protected readonly error = signal<ApiFailure | null>(null);
  protected readonly canManage = computed(() =>
    this.permissions.can(SCOPES.adminConfigUpdate),
  );

  ngOnInit(): void {
    void this.load();
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    this.error.set(null);
    try {
      this.rows.set(await this.api.list());
    } catch (failure) {
      this.error.set(toApiFailure(failure));
    } finally {
      this.loading.set(false);
    }
  }

  protected name(row: IdpServerConfiguration): string {
    return idpDisplayName(row.name);
  }

  protected link(row: IdpServerConfiguration): string[] {
    return idpDetailsUrl(row.name ?? '');
  }

  protected canDelete(row: IdpServerConfiguration): boolean {
    return this.canManage() && !isDefaultIdp(row.name ?? '');
  }

  protected remove(row: IdpServerConfiguration): void {
    const name = row.name ?? '';
    const data: IdpConfirmDialogData = {
      title: `Delete ${idpDisplayName(name)}`,
      message: `Are you sure you want to delete the identity provider configuration ${idpDisplayName(name)}?`,
      confirmLabel: 'Delete',
      action: () => this.api.remove(name),
    };
    this.dialog
      .open<IdpConfirmDialog, IdpConfirmDialogData, boolean>(IdpConfirmDialog, {
        data,
      })
      .afterClosed()
      .subscribe((done) => {
        if (done) {
          this.notification.info(`${idpDisplayName(name)} deleted`);
          void this.load();
        }
      });
  }
}
