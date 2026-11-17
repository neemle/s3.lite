import {
  ChangeDetectionStrategy,
  Component,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogModule,
  MatDialogRef,
} from '@angular/material/dialog';
import { ObjectMutations } from '../data/object-mutations';
import { targetRef } from '../logic/target-ref';
import { ObjectTarget } from '../object-details.types';

/** Confirm making an older version the current one (React: RestoreFileVersion). */
@Component({
  selector: 'app-restore-dialog',
  imports: [MatDialogModule, MatButton],
  templateUrl: './restore-dialog.html',
  styleUrl: './restore-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class RestoreDialog {
  private readonly target = inject<ObjectTarget>(MAT_DIALOG_DATA);
  private readonly dialogRef =
    inject<MatDialogRef<RestoreDialog, boolean>>(MatDialogRef);
  private readonly mutations = inject(ObjectMutations);

  protected readonly name = this.target.object.name ?? '';
  protected readonly versionId = this.target.object.version_id ?? '';
  protected readonly restoring = signal(false);

  protected async confirm(): Promise<void> {
    this.restoring.set(true);
    const restored = await this.mutations.restoreVersion(
      targetRef(this.target),
    );
    this.restoring.set(false);
    if (restored) {
      this.dialogRef.close(true);
    }
  }
}
