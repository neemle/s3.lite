import {
  ChangeDetectionStrategy,
  Component,
  inject,
  signal,
} from '@angular/core';
import { MatIconButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatProgressBar } from '@angular/material/progress-bar';
import { Transfer, TransferStore } from '../data/transfer-store';

/** Floating queue of uploads and downloads with progress, cancel and clear. */
@Component({
  selector: 'app-transfer-panel',
  imports: [MatIcon, MatIconButton, MatProgressBar],
  templateUrl: './transfer-panel.html',
  styleUrl: './transfer-panel.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class TransferPanel {
  protected readonly store = inject(TransferStore);
  protected readonly collapsed = signal(false);

  protected active(transfer: Transfer): boolean {
    return transfer.status === 'queued' || transfer.status === 'active';
  }

  protected icon(transfer: Transfer): string {
    return transfer.kind === 'upload' ? 'upload' : 'download';
  }
}
