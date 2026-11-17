import {
  ChangeDetectionStrategy,
  Component,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import {
  MAT_DIALOG_DATA,
  MatDialogActions,
  MatDialogContent,
  MatDialogRef,
  MatDialogTitle,
} from '@angular/material/dialog';
import { MatProgressSpinner } from '@angular/material/progress-spinner';
import { MatSlideToggle } from '@angular/material/slide-toggle';
import { toApiFailure } from '../../../core/http/api-failure';
import { ErrorBanner } from '../../../shared/error-banner/error-banner';
import { DeleteOptions } from '../data/object-actions';

export interface DeleteObjectsData {
  readonly count: number;
  /** The bucket keeps versions, so "delete all versions" is meaningful. */
  readonly versioned: boolean;
  /** The listing already shows single versions: deleting removes exactly those. */
  readonly versionsMode: boolean;
  readonly canBypass: boolean;
  readonly run: (options: DeleteOptions) => Promise<void>;
}

/** Confirms a delete (single, multiple, optionally all versions) and runs it. */
@Component({
  selector: 'app-delete-objects-dialog',
  imports: [
    MatButton,
    MatDialogTitle,
    MatDialogContent,
    MatDialogActions,
    MatProgressSpinner,
    MatSlideToggle,
    ErrorBanner,
  ],
  templateUrl: './delete-objects-dialog.html',
  styleUrl: './delete-objects-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DeleteObjectsDialog {
  protected readonly data = inject<DeleteObjectsData>(MAT_DIALOG_DATA);
  private readonly ref =
    inject<MatDialogRef<DeleteObjectsDialog, boolean>>(MatDialogRef);

  protected readonly allVersions = signal(false);
  protected readonly bypass = signal(false);
  protected readonly busy = signal(false);
  protected readonly error = signal<{ message: string; detail: string } | null>(
    null,
  );

  protected cancel(): void {
    this.ref.close(false);
  }

  protected async confirm(): Promise<void> {
    this.busy.set(true);
    this.error.set(null);
    try {
      await this.data.run({
        allVersions: this.allVersions(),
        bypass: this.allVersions() && this.bypass(),
      });
      this.ref.close(true);
    } catch (error: unknown) {
      const failure = toApiFailure(error);
      this.error.set({ message: failure.message, detail: failure.detail });
      this.busy.set(false);
    }
  }
}
