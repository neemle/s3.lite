import { MatDialog } from '@angular/material/dialog';
import { firstValueFrom } from 'rxjs';
import { ConfirmData, ConfirmDialog } from './confirm-dialog';

/** Opens the confirmation dialog and resolves to whether the user confirmed. */
export async function confirmAction(
  dialog: MatDialog,
  data: ConfirmData,
): Promise<boolean> {
  const ref = dialog.open<ConfirmDialog, ConfirmData, boolean>(ConfirmDialog, {
    data,
    width: '440px',
  });
  return (await firstValueFrom(ref.afterClosed())) === true;
}
