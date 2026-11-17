import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButton } from '@angular/material/button';
import {
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { NotificationService } from '../../../../core/layout/notification.service';
import { JsonEditor } from '../../common/json-editor/json-editor';
import { EMPTY_POLICY, jsonError } from '../../common/json-text';
import { PoliciesStore } from '../policies.store';

/** Create a policy from a name and a JSON document; closes with the new name. */
@Component({
  selector: 'app-policy-add-dialog',
  imports: [
    FormsModule,
    JsonEditor,
    MatButton,
    MatDialogActions,
    MatDialogClose,
    MatDialogContent,
    MatDialogTitle,
    MatFormField,
    MatInput,
    MatLabel,
  ],
  templateUrl: './policy-add-dialog.html',
  styleUrl: './policy-add-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PolicyAddDialog {
  private readonly store = inject(PoliciesStore);
  private readonly ref = inject(MatDialogRef<PolicyAddDialog, string>);
  private readonly notify = inject(NotificationService);

  protected readonly name = signal('');
  protected readonly document = signal(EMPTY_POLICY);
  protected readonly saving = signal(false);
  protected readonly valid = computed(
    () => this.name().trim() !== '' && jsonError(this.document()) === null,
  );

  protected async save(): Promise<void> {
    if (!this.valid() || this.saving()) {
      return;
    }
    this.saving.set(true);
    const name = this.name().trim();
    try {
      await this.store.add(name, this.document());
      this.ref.close(name);
    } catch (failure) {
      this.notify.error(failure);
      this.saving.set(false);
    }
  }
}
