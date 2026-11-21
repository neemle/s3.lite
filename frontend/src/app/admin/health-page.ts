import { ChangeDetectionStrategy, Component, OnDestroy, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, HealProgress, HealStatus } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { ToastService } from '../core/toast.service';
import { Cell, Cells } from '../shared/charts';
import { Icon } from '../shared/icon';
import { driveFill, driveHealth } from './usage';

const REFRESH_MS = 10_000;
const POLL_MS = 3000;

/** How many of the items a poll of the check returned had a copy that was put back. */
export function repairedIn(progress: HealProgress): number {
  return (progress.Items ?? []).filter((item) => {
    const missing = (drives?: { state: string }[]) => (drives ?? []).filter((drive) => drive.state !== 'ok').length;
    return missing(item.Before?.drives) > missing(item.After?.drives);
  }).length;
}

interface SetView {
  title: { pool: number; set: number };
  state: 'healthy' | 'healing' | 'degraded';
  down: number;
  objects: number;
  cells: Cell[];
}

/** The state of the erasure sets and a check that finds and repairs what is missing or damaged. */
@Component({
  selector: 'app-health-page',
  imports: [Cells, FormsModule, Icon, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .set { display: grid; gap: var(--s3); }
    .set .head { display: flex; align-items: center; gap: var(--s3); flex-wrap: wrap; }
    .set .head h2 { flex: 1; min-width: 8rem; font-size: var(--fs-lg); }
    .meta { color: var(--text-2); font-size: var(--fs-sm); }
    .check { display: grid; gap: var(--s4); }
    .check .controls { display: flex; align-items: center; gap: var(--s4); flex-wrap: wrap; }
    .switchline { display: flex; align-items: center; gap: var(--s3); }
    .progress-line { display: flex; align-items: center; gap: var(--s3); flex-wrap: wrap; }
    .progress-line .spinner { flex: none; }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'hl.title' | t }}</h1>
          <p>{{ 'hl.subtitle' | t }}</p>
        </div>
        <button type="button" class="btn" (click)="load()" [disabled]="loading()"><app-icon name="refresh" [size]="16" />{{ 'common.refresh' | t }}</button>
      </div>

      @if (!status()) {
        @if (failed()) {
          <div class="card empty"><p>{{ 'hl.load.failed' | t }}</p><button type="button" class="btn" (click)="load()">{{ 'common.tryAgain' | t }}</button></div>
        } @else {
          <span class="skeleton" style="height: 10rem"></span>
        }
      } @else {
        @if (offlineNodes().length > 0) {
          <div class="alert warn" role="alert">
            <app-icon name="alert" [size]="20" />
            <div>
              <strong>{{ 'hl.offline.title' | t }}</strong><br />
              {{ 'hl.offline.body' | t }}
              <div class="mono">{{ offlineNodes().join(', ') }}</div>
            </div>
          </div>
        }

        @for (set of sets(); track set.title.pool + '/' + set.title.set) {
          <section class="card set">
            <div class="head">
              <h2>{{ 'hl.set' | t: { pool: set.title.pool + 1, set: set.title.set + 1 } }}</h2>
              <span class="badge" [class.ok]="set.state === 'healthy'" [class.warn]="set.state === 'healing'" [class.bad]="set.state === 'degraded'">{{ setLabel(set) }}</span>
            </div>
            <app-cells [items]="set.cells" />
            <p class="meta">{{ 'hl.set.objects' | t: { count: set.objects } }}</p>
          </section>
        }
        @if ((status()?.ScannedItemsCount ?? 0) > 0) {
          <p class="meta">{{ 'hl.scanned' | t: { count: status()?.ScannedItemsCount ?? 0 } }}</p>
        }

        <section class="card check">
          <div class="card-head"><div><h2>{{ 'hl.check.title' | t }}</h2><p>{{ 'hl.check.body' | t }}</p></div></div>
          @if (running()) {
            <div class="progress-line" role="status">
              <span class="spinner"></span>
              <span>{{ 'hl.check.running' | t }} {{ 'hl.check.counts' | t: { count: scanned(), repaired: repaired() } }}</span>
              <button type="button" class="btn" (click)="stop()">{{ 'hl.check.stop' | t }}</button>
            </div>
          } @else {
            <div class="controls">
              <label class="switchline">
                <span class="switch"><input type="checkbox" [ngModel]="deep()" (ngModelChange)="deep.set($event)" name="deep" /><span class="track" aria-hidden="true"></span></span>
                <span><strong>{{ 'hl.check.deep' | t }}</strong><br /><span class="muted">{{ 'hl.check.deepHint' | t }}</span></span>
              </label>
              <button type="button" class="btn primary" (click)="start()"><app-icon name="play" [size]="16" />{{ 'hl.check.start' | t }}</button>
            </div>
            @if (summary()) {
              <p class="alert" [class.ok]="summaryOk()" [class.bad]="!summaryOk()" role="status">
                <app-icon [name]="summaryOk() ? 'check-circle' : 'alert'" [size]="18" />
                <span>{{ summary() }}</span>
              </p>
            }
          }
        </section>
      }
    </div>
  `,
})
export class HealthPage implements OnInit, OnDestroy {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  protected readonly i18n = inject(I18n);

  protected readonly status = signal<HealStatus | null>(null);
  protected readonly loading = signal(false);
  protected readonly failed = signal(false);
  protected readonly deep = signal(false);
  protected readonly running = signal(false);
  protected readonly scanned = signal(0);
  protected readonly repaired = signal(0);
  protected readonly summary = signal('');
  protected readonly summaryOk = signal(true);
  private token = '';
  private refresh: ReturnType<typeof setInterval> | undefined;
  private poll: ReturnType<typeof setTimeout> | undefined;

  protected readonly offlineNodes = computed(() => this.status()?.offline_nodes ?? []);
  protected readonly sets = computed<SetView[]>(() =>
    (this.status()?.sets ?? []).map((set) => {
      const drives = set.disks ?? [];
      const down = drives.filter((drive) => drive.state !== 'ok').length;
      return {
        title: { pool: set.pool_index, set: set.set_index },
        state: down > 0 ? 'degraded' : set.heal_status ? 'healing' : 'healthy',
        down,
        objects: set.total_objects,
        cells: drives.map<Cell>((drive, index) => ({
          label: String((drive.disk_index ?? index) + 1),
          state: driveHealth(drive),
          fill: driveFill(drive),
          detail: this.i18n.t('ov.drives.detail', { endpoint: drive.endpoint, server: drive.endpoint, state: drive.state, used: this.i18n.bytes(drive.totalspace - drive.availspace), total: this.i18n.bytes(drive.totalspace) }),
        })),
      } as SetView;
    }),
  );

  ngOnInit(): void {
    void this.load();
    this.refresh = setInterval(() => void this.load(true), REFRESH_MS);
  }

  ngOnDestroy(): void {
    clearInterval(this.refresh);
    clearTimeout(this.poll);
  }

  protected setLabel(set: SetView): string {
    return set.state === 'degraded' ? this.i18n.t('hl.set.degraded', { count: set.down }) : this.i18n.t(set.state === 'healing' ? 'hl.set.healing' : 'hl.set.healthy');
  }

  protected async load(quiet = false): Promise<void> {
    this.loading.set(true);
    try {
      this.status.set(await this.admin.healStatus());
      this.failed.set(false);
    } catch (error) {
      if (!quiet || !this.status()) {
        this.failed.set(!this.status());
        this.toasts.error(error);
      }
    } finally {
      this.loading.set(false);
    }
  }

  protected async start(): Promise<void> {
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('hl.check.confirm.title'),
      message: this.i18n.t('hl.check.confirm.body'),
      confirm: this.i18n.t('hl.check.start'),
      cancel: this.i18n.t('common.cancel'),
    });
    if (!confirmed) {
      return;
    }
    try {
      const started = await this.admin.startHeal(this.deep());
      this.token = started.clientToken;
      this.scanned.set(0);
      this.repaired.set(0);
      this.summary.set('');
      this.running.set(true);
      this.toasts.success(this.i18n.t('hl.check.started'));
      this.schedulePoll();
    } catch (error) {
      this.toasts.error(error);
    }
  }

  private schedulePoll(): void {
    this.poll = setTimeout(() => void this.check(), POLL_MS);
  }

  /** Asks how the check is going; the items it handled since the last question are counted. */
  private async check(): Promise<void> {
    try {
      const progress = await this.admin.healProgress(this.token);
      this.scanned.update((count) => count + (progress.Items?.length ?? 0));
      this.repaired.update((count) => count + repairedIn(progress));
      const state = (progress.Summary ?? '').toLowerCase();
      if (state === 'finished') {
        this.finish('hl.check.finished', true);
      } else if (state === 'stopped') {
        this.finish('hl.check.stopped', true);
      } else if (state === 'failed') {
        this.finish(this.i18n.t('hl.check.failed', { reason: progress.FailureDetail ?? '' }), false);
      } else {
        this.schedulePoll();
      }
    } catch (error) {
      this.running.set(false);
      this.toasts.error(error);
    }
  }

  private finish(message: string, ok: boolean): void {
    this.running.set(false);
    const text = message.startsWith('hl.') ? this.i18n.t(message as 'hl.check.finished') : message;
    this.summary.set(`${text}. ${this.i18n.t('hl.check.counts', { count: this.scanned(), repaired: this.repaired() })}`);
    this.summaryOk.set(ok);
    void this.load(true);
  }

  protected async stop(): Promise<void> {
    try {
      await this.admin.stopHeal();
    } catch (error) {
      this.toasts.error(error);
    }
    clearTimeout(this.poll);
    this.finish('hl.check.stopped', true);
  }
}
