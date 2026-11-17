import { Clipboard } from '@angular/cdk/clipboard';
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  signal,
} from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MAT_DIALOG_DATA, MatDialogModule } from '@angular/material/dialog';
import { MatFormField, MatLabel } from '@angular/material/form-field';
import { MatInput } from '@angular/material/input';
import { MatProgressBar } from '@angular/material/progress-bar';
import { NotificationService } from '../../../core/layout/notification.service';
import { ObjectMutations } from '../data/object-mutations';
import { targetRef } from '../logic/target-ref';
import { ObjectTarget } from '../object-details.types';
import {
  Duration,
  describeDuration,
  defaultDuration,
  toSeconds,
} from './share-duration';

const DEBOUNCE_MS = 300;

/** Presigned share link for one object version with a chosen validity (React: ShareFile). */
@Component({
  selector: 'app-share-dialog',
  imports: [
    MatDialogModule,
    MatButton,
    MatFormField,
    MatLabel,
    MatInput,
    MatProgressBar,
  ],
  templateUrl: './share-dialog.html',
  styleUrl: './share-dialog.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ShareDialog {
  private readonly target = inject<ObjectTarget>(MAT_DIALOG_DATA);
  private readonly mutations = inject(ObjectMutations);
  private readonly clipboard = inject(Clipboard);
  private readonly notify = inject(NotificationService);

  protected readonly name = this.target.object.name ?? '';
  protected readonly maxSeconds = signal(0);
  protected readonly duration = signal<Duration>({
    days: 0,
    hours: 0,
    minutes: 0,
  });
  protected readonly url = signal('');
  protected readonly loading = signal(true);
  protected readonly seconds = computed(() => toSeconds(this.duration()));
  protected readonly maxText = computed(() =>
    describeDuration(this.maxSeconds()),
  );
  protected readonly valid = computed(
    () => this.seconds() >= 1 && this.seconds() <= this.maxSeconds(),
  );

  constructor() {
    void this.init();
    effect((onCleanup) => {
      const seconds = this.seconds();
      if (!this.valid()) {
        this.url.set('');
        return;
      }
      const timer = setTimeout(() => void this.generate(seconds), DEBOUNCE_MS);
      onCleanup(() => clearTimeout(timer));
    });
  }

  protected setPart(part: keyof Duration, raw: string): void {
    const value = Math.max(0, Math.floor(Number(raw) || 0));
    this.duration.update((current) => ({ ...current, [part]: value }));
  }

  protected copy(): void {
    if (this.clipboard.copy(this.url())) {
      this.notify.info('Share URL copied to clipboard');
    }
  }

  private async init(): Promise<void> {
    const max = (await this.mutations.maxShareSeconds()) ?? 0;
    this.maxSeconds.set(max);
    this.duration.set(defaultDuration(max));
    this.loading.set(false);
  }

  private async generate(seconds: number): Promise<void> {
    this.loading.set(true);
    const link = await this.mutations.share(targetRef(this.target), seconds);
    if (seconds === this.seconds()) {
      this.url.set(link ?? '');
      this.loading.set(false);
    }
  }
}
