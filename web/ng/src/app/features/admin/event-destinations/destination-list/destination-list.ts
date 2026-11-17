import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { MatTableModule } from '@angular/material/table';
import { MatTooltip } from '@angular/material/tooltip';
import { RouterLink } from '@angular/router';
import { NotificationService } from '../../../../core/layout/notification.service';
import { PermissionService } from '../../../../core/permissions/permission.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { PageHeader } from '../../../../shared/page-header/page-header';
import { confirmAction } from '../../../../shared/confirm-dialog/confirm-dialog-opener';
import { ADMIN_SCOPES } from '../../common/admin-scopes';
import {
  Destination,
  EventDestinationsStore,
} from '../event-destinations.store';

/** Configured notification targets: search, refresh, add, delete (reset). */
@Component({
  selector: 'app-event-destination-list',
  imports: [
    ErrorBanner,
    FormsModule,
    LoadingState,
    MatButton,
    MatFormField,
    MatIcon,
    MatIconButton,
    MatInput,
    MatLabel,
    MatTableModule,
    MatTooltip,
    PageHeader,
    RouterLink,
  ],
  providers: [EventDestinationsStore],
  templateUrl: './destination-list.html',
  styleUrl: './destination-list.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DestinationList {
  protected readonly store = inject(EventDestinationsStore);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);
  private readonly permissions = inject(PermissionService);

  protected readonly filter = signal('');
  protected readonly columns = ['status', 'service', 'actions'];
  protected readonly canWrite = computed(() =>
    this.permissions.can(ADMIN_SCOPES.configUpdate),
  );
  protected readonly visible = computed(() => {
    const term = this.filter().trim();
    return this.store
      .destinations()
      .filter((d) => d.serviceName.includes(term));
  });

  constructor() {
    void this.store.load();
  }

  protected async remove(destination: Destination): Promise<void> {
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Endpoint',
      message:
        `Are you sure you want to delete the event destination ` +
        `${destination.serviceName} which is ${destination.status}?`,
    });
    if (!confirmed) {
      return;
    }
    try {
      await this.store.remove(destination);
      this.notify.info('Event destination deleted');
    } catch (failure) {
      this.notify.error(failure);
    }
  }
}
