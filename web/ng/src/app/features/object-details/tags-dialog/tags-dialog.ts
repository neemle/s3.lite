import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  signal,
} from '@angular/core';
import { MatButton, MatIconButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogModule,
  MatDialogRef,
} from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatIcon } from '@angular/material/icon';
import { MatInput } from '@angular/material/input';
import { ObjectMutations } from '../data/object-mutations';
import { targetRef } from '../logic/target-ref';
import { ObjectTarget } from '../object-details.types';
import { TagRow, tagsError, toRows, toTagMap } from './tag-rows';

/** Edit all tags of one object version at once (React: TagsModal). Closes with true when saved. */
@Component({
  selector: 'app-tags-dialog',
  imports: [
    MatDialogModule,
    MatButton,
    MatIconButton,
    MatFormField,
    MatLabel,
    MatInput,
    MatIcon,
  ],
  templateUrl: './tags-dialog.html',
  styleUrl: './tags-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class TagsDialog {
  private readonly target = inject<ObjectTarget>(MAT_DIALOG_DATA);
  private readonly dialogRef =
    inject<MatDialogRef<TagsDialog, boolean>>(MatDialogRef);
  private readonly mutations = inject(ObjectMutations);

  protected readonly rows = signal<readonly TagRow[]>(
    toRows(this.target.object.tags),
  );
  protected readonly saving = signal(false);
  protected readonly error = computed(() => tagsError(this.rows()));
  protected readonly name = this.target.object.name ?? '';

  protected add(): void {
    this.rows.update((rows) => [...rows, { key: '', value: '' }]);
  }

  protected remove(index: number): void {
    this.rows.update((rows) => rows.filter((_, i) => i !== index));
  }

  protected edit(index: number, field: keyof TagRow, value: string): void {
    this.rows.update((rows) =>
      rows.map((row, i) => (i === index ? { ...row, [field]: value } : row)),
    );
  }

  protected async save(): Promise<void> {
    this.saving.set(true);
    const saved = await this.mutations.setTags(
      targetRef(this.target),
      toTagMap(this.rows()),
    );
    this.saving.set(false);
    if (saved) {
      this.dialogRef.close(true);
    }
  }
}
