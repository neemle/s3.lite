import { MatDialog } from '@angular/material/dialog';
import { firstValueFrom } from 'rxjs';
import { SelectionDialog, SelectionDialogData } from './selection-dialog';

/** Opens the selection dialog; resolves to true once the selection was saved. */
export async function selectNames(
  dialog: MatDialog,
  data: SelectionDialogData,
): Promise<boolean> {
  const ref = dialog.open<SelectionDialog, SelectionDialogData, boolean>(
    SelectionDialog,
    { data, width: '520px' },
  );
  return (await firstValueFrom(ref.afterClosed())) === true;
}
