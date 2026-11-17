import { MatDialog } from '@angular/material/dialog';
import { firstValueFrom } from 'rxjs';
import { UserListStore } from '../../state/user-list.store';
import { UserDeleteData, UserDeleteDialog } from './user-delete-dialog';

/** Opens the user delete dialog; resolves to true once the users were deleted. */
export async function openUserDelete(
  dialog: MatDialog,
  store: UserListStore,
  users: readonly string[],
): Promise<boolean> {
  const data: UserDeleteData = {
    users,
    checkAccounts: () => store.accountsOf(users),
    remove: () => store.remove(users),
  };
  const ref = dialog.open<UserDeleteDialog, UserDeleteData, boolean>(
    UserDeleteDialog,
    { data, width: '520px' },
  );
  return (await firstValueFrom(ref.afterClosed())) === true;
}
