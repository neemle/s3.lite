import { ComponentType } from '@angular/cdk/portal';
import { Injectable, inject } from '@angular/core';
import { MatDialog } from '@angular/material/dialog';
import { firstValueFrom } from 'rxjs';
import type { DeleteDialogData } from '../delete-dialog/delete-dialog';
import type { PreviewDialogData } from '../preview-dialog/preview-dialog';
import type { RetentionDialogData } from '../retention-dialog/retention-dialog';
import { ObjectTarget } from '../object-details.types';

const NARROW = '480px';
const WIDE = '800px';

/** Opens the object dialogs (lazy loaded). Each call resolves to true when the object changed. */
@Injectable({ providedIn: 'root' })
export class ObjectDialogs {
  private readonly dialog = inject(MatDialog);

  async tags(target: ObjectTarget): Promise<boolean> {
    const { TagsDialog } = await import('../tags-dialog/tags-dialog');
    return this.open(TagsDialog, target, '560px');
  }

  async retention(data: RetentionDialogData): Promise<boolean> {
    const { RetentionDialog } =
      await import('../retention-dialog/retention-dialog');
    return this.open(RetentionDialog, data, NARROW);
  }

  async legalHold(target: ObjectTarget): Promise<boolean> {
    const { LegalHoldDialog } =
      await import('../legal-hold-dialog/legal-hold-dialog');
    return this.open(LegalHoldDialog, target, NARROW);
  }

  async share(target: ObjectTarget): Promise<boolean> {
    const { ShareDialog } = await import('../share-dialog/share-dialog');
    return this.open(ShareDialog, target, '560px');
  }

  async remove(data: DeleteDialogData): Promise<boolean> {
    const { DeleteDialog } = await import('../delete-dialog/delete-dialog');
    return this.open(DeleteDialog, data, NARROW);
  }

  async restore(target: ObjectTarget): Promise<boolean> {
    const { RestoreDialog } = await import('../restore-dialog/restore-dialog');
    return this.open(RestoreDialog, target, NARROW);
  }

  async preview(data: PreviewDialogData): Promise<void> {
    const { PreviewDialog } = await import('../preview-dialog/preview-dialog');
    await this.open(PreviewDialog, data, WIDE);
  }

  private async open<T, D>(
    component: ComponentType<T>,
    data: D,
    width: string,
  ): Promise<boolean> {
    const ref = this.dialog.open<T, D, boolean>(component, {
      data,
      width,
      maxWidth: '95vw',
    });
    return (await firstValueFrom(ref.afterClosed())) === true;
  }
}
