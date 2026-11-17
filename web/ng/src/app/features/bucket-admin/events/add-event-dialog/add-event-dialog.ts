import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import { MatCheckbox } from '@angular/material/checkbox';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatOption, MatSelect } from '@angular/material/select';
import { NotificationEventType } from '../../../../api/models/notification-event-type';
import { NotificationService } from '../../../../core/layout/notification.service';
import { NewEvent } from '../events.store';

export interface AddEventData {
  readonly arns: readonly string[];
  readonly save: (event: NewEvent) => Promise<void>;
}

interface EventChoice {
  readonly label: string;
  readonly value: NotificationEventType;
}

const EVENT_CHOICES: readonly EventChoice[] = [
  { label: 'PUT - Object Uploaded', value: 'put' },
  { label: 'GET - Object accessed', value: 'get' },
  { label: 'DELETE - Object Deleted', value: 'delete' },
  { label: 'REPLICA - Object Replicated', value: 'replica' },
  { label: 'ILM - Object Transitioned', value: 'ilm' },
  {
    label:
      'SCANNER - Object has too many versions / Prefixes has too many sub-folders',
    value: 'scanner',
  },
];

/** Subscribe to bucket events: ARN, prefix/suffix filters and event types. */
@Component({
  selector: 'app-bucket-add-event-dialog',
  imports: [
    FormsModule,
    MatButton,
    MatCheckbox,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatFormField,
    MatInput,
    MatLabel,
    MatOption,
    MatSelect,
  ],
  templateUrl: './add-event-dialog.html',
  styleUrl: './add-event-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AddEventDialog {
  protected readonly data = inject<AddEventData>(MAT_DIALOG_DATA);
  private readonly ref = inject(MatDialogRef<AddEventDialog>);
  private readonly notify = inject(NotificationService);

  protected readonly choices = EVENT_CHOICES;
  protected readonly arn = signal('');
  protected readonly prefix = signal('');
  protected readonly suffix = signal('');
  protected readonly selected = signal<readonly NotificationEventType[]>([]);
  protected readonly saving = signal(false);
  protected readonly valid = computed(
    () => this.arn() !== '' && this.selected().length > 0,
  );

  protected toggle(value: NotificationEventType, checked: boolean): void {
    this.selected.update((all) =>
      checked ? [...all, value] : all.filter((v) => v !== value),
    );
  }

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    try {
      await this.data.save({
        arn: this.arn(),
        events: this.selected(),
        prefix: this.prefix(),
        suffix: this.suffix(),
      });
      this.ref.close(true);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
