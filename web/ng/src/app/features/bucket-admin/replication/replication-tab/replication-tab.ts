import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  signal,
  untracked,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import { MatCheckbox } from '@angular/material/checkbox';
import { MatDialog } from '@angular/material/dialog';
import { MatIcon } from '@angular/material/icon';
import { MatTableModule } from '@angular/material/table';
import { MatTooltip } from '@angular/material/tooltip';
import { BucketReplicationRule } from '../../../../api/models/bucket-replication-rule';
import { NotificationService } from '../../../../core/layout/notification.service';
import { ErrorBanner } from '../../../../shared/error-banner/error-banner';
import { LoadingState } from '../../../../shared/loading-state/loading-state';
import { bucketCan } from '../../common/bucket-access';
import { injectBucketName } from '../../common/bucket-route/bucket-route';
import { BUCKET_ACCESS } from '../../common/bucket-scopes';
import { confirmAction } from '../../../../shared/confirm-dialog/confirm-dialog-opener';
import { TabSection } from '../../common/tab-section/tab-section';
import {
  AddReplicationData,
  AddReplicationDialog,
} from '../add-replication-dialog/add-replication-dialog';
import {
  EditReplicationData,
  EditReplicationDialog,
} from '../edit-replication-dialog/edit-replication-dialog';
import { ReplicationStore } from '../replication.store';
import { destinationName } from '../replication-request';

/** Replication rules of the bucket: list, add, edit, delete one or several. */
@Component({
  selector: 'app-bucket-replication-tab',
  imports: [
    ErrorBanner,
    LoadingState,
    MatButton,
    MatCheckbox,
    MatIcon,
    MatIconButton,
    MatTableModule,
    MatTooltip,
    TabSection,
  ],
  providers: [ReplicationStore],
  templateUrl: './replication-tab.html',
  styleUrl: './replication-tab.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ReplicationTab {
  protected readonly store = inject(ReplicationStore);
  private readonly dialog = inject(MatDialog);
  private readonly notify = inject(NotificationService);
  protected readonly bucket = injectBucketName();
  protected readonly canRead = bucketCan(
    this.bucket,
    BUCKET_ACCESS.readReplication,
  );
  protected readonly canWrite = bucketCan(
    this.bucket,
    BUCKET_ACCESS.writeReplication,
  );
  protected readonly columns = [
    'select',
    'priority',
    'destination',
    'prefix',
    'tags',
    'status',
    'actions',
  ];
  protected readonly selected = signal<readonly string[]>([]);
  protected readonly allSelected = computed(
    () =>
      this.store.rules().length > 0 &&
      this.selected().length === this.store.rules().length,
  );
  protected readonly destinationName = destinationName;

  constructor() {
    effect(() => {
      const bucket = this.bucket();
      if (bucket && this.canRead()) {
        untracked(() => void this.reload(bucket));
      }
    });
  }

  private async reload(bucket: string): Promise<void> {
    this.selected.set([]);
    await this.store.load(bucket);
  }

  protected toggleAll(checked: boolean): void {
    this.selected.set(checked ? this.store.rules().map((r) => r.id ?? '') : []);
  }

  protected toggle(id: string, checked: boolean): void {
    this.selected.update((ids) =>
      checked ? [...ids, id] : ids.filter((x) => x !== id),
    );
  }

  protected add(): void {
    const save = (form: Parameters<AddReplicationData['save']>[0]) =>
      this.store.add(this.bucket(), form);
    const data: AddReplicationData = {
      nextPriority: this.store.rules().length + 1,
      save,
    };
    this.dialog.open(AddReplicationDialog, { data, width: '620px' });
  }

  protected edit(rule: BucketReplicationRule): void {
    const bucket = this.bucket();
    const ruleId = rule.id ?? '';
    const data: EditReplicationData = {
      ruleId,
      load: () => this.store.getRule(bucket, ruleId),
      save: (edit) => this.store.update(bucket, ruleId, edit),
    };
    this.dialog.open(EditReplicationDialog, { data, width: '560px' });
  }

  protected async remove(rule: BucketReplicationRule): Promise<void> {
    const id = rule.id ?? '';
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Replication Rule',
      message: `Are you sure you want to delete replication rule ${id}?`,
    });
    if (confirmed) {
      await this.run(
        () => this.store.remove(this.bucket(), id),
        'Rule deleted',
      );
    }
  }

  protected async removeSelected(): Promise<void> {
    const ids = this.selected();
    const confirmed = await confirmAction(this.dialog, {
      title: 'Delete Selected Replication Rules',
      message: `Are you sure you want to remove the selected replication rules of bucket ${this.bucket()}?`,
      phrase: 'Yes, I am sure',
    });
    if (confirmed) {
      await this.run(
        () => this.store.removeSelected(this.bucket(), ids),
        'Rules deleted',
      );
    }
  }

  private async run(action: () => Promise<void>, done: string): Promise<void> {
    try {
      await action();
      this.selected.set([]);
      this.notify.info(done);
    } catch (failure) {
      this.notify.error(failure);
    }
  }
}
