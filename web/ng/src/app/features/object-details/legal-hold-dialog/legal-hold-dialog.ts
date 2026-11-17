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
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { ObjectMutations } from '../data/object-mutations';
import { isLegalHoldOn } from '../logic/format';
import { targetRef } from '../logic/target-ref';
import { ObjectTarget } from '../object-details.types';

/** Turn the legal hold of one object version on or off (React: SetLegalHoldModal). */
@Component({
  selector: 'app-legal-hold-dialog',
  imports: [MatDialogModule, MatButton, MatSlideToggle],
  templateUrl: './legal-hold-dialog.html',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LegalHoldDialog {
  private readonly target = inject<ObjectTarget>(MAT_DIALOG_DATA);
  private readonly dialogRef =
    inject<MatDialogRef<LegalHoldDialog, boolean>>(MatDialogRef);
  private readonly mutations = inject(ObjectMutations);

  protected readonly name = this.target.object.name ?? '';
  protected readonly enabled = signal(
    isLegalHoldOn(this.target.object.legal_hold_status),
  );
  protected readonly saving = signal(false);

  protected async save(): Promise<void> {
    this.saving.set(true);
    const saved = await this.mutations.setLegalHold(
      targetRef(this.target),
      this.enabled(),
    );
    this.saving.set(false);
    if (saved) {
      this.dialogRef.close(true);
    }
  }
}
