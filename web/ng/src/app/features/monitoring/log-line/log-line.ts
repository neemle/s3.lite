import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
  signal,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import {
  ConsoleLog,
  logDetails,
  logEpoch,
  logTitle,
  stripAnsi,
} from '../data/console-log';
import { formatDateTime } from '../data/format';

/** One console log entry: a summary row that expands to the full message or error details. */
@Component({
  selector: 'app-log-line',
  imports: [MatIcon],
  templateUrl: './log-line.html',
  styleUrl: './log-line.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LogLine {
  readonly log = input.required<ConsoleLog>();
  protected readonly open = signal(false);

  protected readonly time = computed(() => {
    const epoch = logEpoch(this.log().time);
    return epoch === null ? 'n/a' : formatDateTime(epoch);
  });
  protected readonly title = computed(() => logTitle(this.log()));
  protected readonly message = computed(() => stripAnsi(this.log().consoleMsg));
  protected readonly details = computed(() => logDetails(this.log()));

  protected toggle(): void {
    this.open.update((value) => !value);
  }
}
