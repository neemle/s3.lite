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
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogClose,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { cleanFolderName } from '../data/object-path';

export interface CreateFolderData {
  readonly location: string;
  /** Keys directly below the current prefix, to reject names that clash with a file. */
  readonly existingKeys: readonly string[];
  readonly prefix: string;
}

/** Asks for a folder name; closes with the cleaned name (nested paths allowed). */
@Component({
  selector: 'app-create-folder-dialog',
  imports: [
    FormsModule,
    MatButton,
    MatDialogTitle,
    MatDialogContent,
    MatDialogActions,
    MatDialogClose,
    MatFormField,
    MatLabel,
    MatInput,
  ],
  templateUrl: './create-folder-dialog.html',
  styleUrl: './create-folder-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class CreateFolderDialog {
  protected readonly data = inject<CreateFolderData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<CreateFolderDialog, string>>(MatDialogRef);

  protected readonly name = signal('');
  protected readonly cleaned = computed(() => cleanFolderName(this.name()));
  protected readonly clash = computed(() =>
    this.data.existingKeys.includes(`${this.data.prefix}${this.cleaned()}`),
  );
  protected readonly valid = computed(
    () => this.cleaned() !== '' && !this.clash(),
  );

  protected submit(): void {
    if (this.valid()) {
      this.ref.close(this.cleaned());
    }
  }
}
