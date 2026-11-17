import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { ServerRestart } from '../../../core/layout/server-restart';

@Component({
  selector: 'app-restart-banner',
  imports: [MatButton, MatIcon],
  templateUrl: './restart-banner.html',
  styleUrl: './restart-banner.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class RestartBanner {
  protected readonly restart = inject(ServerRestart);
}
