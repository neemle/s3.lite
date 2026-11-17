import { Injectable, inject } from '@angular/core';
import { MatSnackBar } from '@angular/material/snack-bar';
import { toApiFailure } from '../http/api-failure';

/** Toast messages (the React snackbar). */
@Injectable({ providedIn: 'root' })
export class NotificationService {
  private readonly snackBar = inject(MatSnackBar);

  info(message: string): void {
    this.snackBar.open(message, 'Close', { duration: 5000 });
  }

  error(error: unknown): void {
    const failure = toApiFailure(error);
    const text = failure.detail
      ? `${failure.message}: ${failure.detail}`
      : failure.message;
    this.snackBar.open(text, 'Close', {
      duration: 10000,
      panelClass: 's3l-toast-error',
    });
  }
}
