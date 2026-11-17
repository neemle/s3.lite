import {
  ChangeDetectionStrategy,
  Component,
  computed,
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
import { targetRef } from '../logic/target-ref';
import { ObjectRef, ObjectTarget } from '../object-details.types';

export interface DeleteDialogData extends ObjectTarget {
  /** Delete only the shown version instead of the object. */
  readonly versionSpecific: boolean;
  /** The bucket keeps versions, so "delete all versions" is offered. */
  readonly versioned: boolean;
  /** The user may bypass a governance retention (and the bucket default is governance). */
  readonly canBypass: boolean;
}

/** Confirm deleting an object or one version of it (React: DeleteObject). Closes with true when deleted. */
@Component({
  selector: 'app-delete-dialog',
  imports: [MatDialogModule, MatButton, MatSlideToggle],
  templateUrl: './delete-dialog.html',
  styleUrl: './delete-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DeleteDialog {
  protected readonly data = inject<DeleteDialogData>(MAT_DIALOG_DATA);
  private readonly dialogRef =
    inject<MatDialogRef<DeleteDialog, boolean>>(MatDialogRef);
  private readonly mutations = inject(ObjectMutations);

  protected readonly name = this.data.object.name ?? '';
  protected readonly versionId = this.data.versionSpecific
    ? (this.data.object.version_id ?? '')
    : '';
  protected readonly allVersions = signal(false);
  protected readonly bypass = signal(false);
  protected readonly deleting = signal(false);
  protected readonly showAllVersions =
    this.data.versioned && !this.data.versionSpecific;
  protected readonly showBypass = computed(
    () =>
      this.data.canBypass && (this.allVersions() || this.data.versionSpecific),
  );

  protected async confirm(): Promise<void> {
    this.deleting.set(true);
    const deleted = await this.mutations.deleteObject(this.reference(), {
      allVersions: this.allVersions(),
      bypassGovernance: this.showBypass() && this.bypass(),
    });
    this.deleting.set(false);
    if (deleted) {
      this.dialogRef.close(true);
    }
  }

  private reference(): ObjectRef {
    return { ...targetRef(this.data), versionId: this.versionId };
  }
}
