import { MatDialog } from '@angular/material/dialog';
import { firstValueFrom } from 'rxjs';
import { ConfirmData, ConfirmDialog } from './confirm-dialog';

/** Opens the confirmation dialog; resolves to true once the action ran successfully. */
export async function confirmAction(
  dialog: MatDialog,
  data: ConfirmData,
): Promise<boolean> {
  const ref = dialog.open<ConfirmDialog, ConfirmData, boolean>(ConfirmDialog, {
    data,
    width: '460px',
  });
  return (await firstValueFrom(ref.afterClosed())) === true;
}
