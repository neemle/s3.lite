import { ChangeDetectionStrategy, Component, OnDestroy, OnInit, computed, inject, signal } from '@angular/core';
import { AdminService, DriveInfo, PoolInfo, ServerInfo } from '../core/admin.service';
import { DialogService } from '../core/dialog.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { ToastService } from '../core/toast.service';
import { Cell, Cells } from '../shared/charts';
import { Icon } from '../shared/icon';
import { driveFill, driveHealth, groupDrives } from './usage';

export type PoolState = 'active' | 'decommissioning' | 'decommissioned' | 'failed';

/** Where a pool is in its retirement. */
export function poolState(pool: PoolInfo): PoolState {
  const info = pool.decommissionInfo;
  if (!info) {
    return 'active';
  }
  if (info.complete) {
    return 'decommissioned';
  }
  if (info.failed) {
    return 'failed';
  }
  const started = !!info.startTime && !info.startTime.startsWith('0001');
  return started && !info.canceled ? 'decommissioning' : 'active';
}

/** How much of the data of a retiring pool has moved, from 0 to 100. */
export function movedPercent(pool: PoolInfo): number {
  const info = pool.decommissionInfo;
  if (!info || info.totalSize <= 0) {
    return 0;
  }
  return Math.min(100, Math.max(0, Math.round(((info.totalSize - info.currentSize) / info.totalSize) * 100)));
}

interface PoolView {
  pool: PoolInfo;
  state: PoolState;
  total: number;
  used: number;
  fill: number;
  sets: { set: number; cells: Cell[]; drives: (DriveInfo & { server: string })[] }[];
  driveCount: number;
}

const REFRESH_MS = 5000;

/** The pools of drives and the drives in them, and the retirement of a pool. */
@Component({
  selector: 'app-drives-page',
  imports: [Cells, Icon, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .pool { display: grid; gap: var(--s4); }
    .head { display: flex; align-items: center; gap: var(--s3); flex-wrap: wrap; }
    .head h2 { flex: 1; min-width: 8rem; }
    .meta { display: flex; gap: var(--s5); flex-wrap: wrap; color: var(--text-2); }
    .space { display: grid; gap: var(--s2); }
    .space p { color: var(--text-2); font-size: var(--fs-sm); }
    .set h3 { font-size: var(--fs-sm); color: var(--text-2); font-weight: 600; margin-bottom: var(--s2); }
    details summary { cursor: pointer; color: var(--text-2); font-weight: 500; padding: var(--s1) 0; }
    details[open] summary { margin-bottom: var(--s3); }
    .cmd { margin: 0; padding: var(--s3); background: var(--surface-2); border-radius: var(--r-sm); overflow-wrap: anywhere; font-family: var(--mono); font-size: var(--fs-sm); }
    .progress-note { display: flex; align-items: center; gap: var(--s3); flex-wrap: wrap; }
    .progress-note p { flex: 1; min-width: 12rem; }
    .meter { display: flex; align-items: center; gap: var(--s2); min-width: 8rem; }
    .meter .progress { flex: 1; }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'drv.title' | t }}</h1>
          <p>{{ 'drv.subtitle' | t }}</p>
        </div>
        <button type="button" class="btn" (click)="load()" [disabled]="loading()"><app-icon name="refresh" [size]="16" />{{ 'common.refresh' | t }}</button>
      </div>

      @if (loading() && views().length === 0) {
        <span class="skeleton" style="height: 14rem"></span>
      } @else {
        @for (view of views(); track view.pool.id) {
          <section class="card pool">
            <div class="head">
              <h2>{{ 'drv.pool' | t: { pool: view.pool.id + 1 } }}</h2>
              <span class="badge" [class.ok]="view.state === 'active'" [class.warn]="view.state === 'decommissioning'" [class.bad]="view.state === 'failed'">{{ stateLabel(view.state) }}</span>
              @if (view.state === 'decommissioning') {
                <button type="button" class="btn" (click)="cancel(view)">{{ 'drv.cancel' | t }}</button>
              } @else if (view.state === 'active') {
                <button type="button" class="btn danger" (click)="retire(view)" [disabled]="views().length < 2" [title]="views().length < 2 ? ('drv.retire.only' | t) : ''">{{ 'drv.retire' | t }}</button>
              }
            </div>
            <div class="meta">
              <span>{{ 'drv.drives' | t: { count: view.driveCount } }}</span>
              <span>{{ 'drv.sets' | t: { count: view.sets.length } }}</span>
            </div>
            @if (view.total > 0) {
              <div class="space">
                <div class="progress" [class.warn]="view.fill >= 80 && view.fill < 90" [class.bad]="view.fill >= 90" role="img" [attr.aria-label]="view.fill + '%'"><span [style.width.%]="view.fill"></span></div>
                <p>{{ 'drv.space' | t: { used: i18n.bytes(view.used), total: i18n.bytes(view.total) } }}</p>
              </div>
            }
            @if (view.state === 'decommissioning' && view.pool.decommissionInfo; as moving) {
              <div class="progress-note">
                <div class="meter"><div class="progress"><span [style.width.%]="moved(view.pool)"></span></div></div>
                <p>{{ 'drv.progress' | t: { percent: moved(view.pool), count: moving.objectsDecommissioned } }}</p>
              </div>
            }
            @for (set of view.sets; track set.set) {
              <div class="set">
                <h3>{{ 'ov.drives.set' | t: { set: set.set + 1 } }}</h3>
                <app-cells [items]="set.cells" />
              </div>
            }
            <details>
              <summary>{{ 'drv.showDrives' | t }}</summary>
              <div class="table-wrap">
                <table class="table">
                  <thead>
                    <tr>
                      <th>{{ 'drv.col.drive' | t }}</th>
                      <th>{{ 'drv.col.server' | t }}</th>
                      <th>{{ 'drv.col.state' | t }}</th>
                      <th>{{ 'drv.col.usage' | t }}</th>
                      <th class="num">{{ 'drv.col.free' | t }}</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (set of view.sets; track set.set) {
                      @for (drive of set.drives; track drive.endpoint + drive.server) {
                        <tr>
                          <td class="mono">{{ drive.endpoint }}</td>
                          <td>{{ drive.server }}</td>
                          <td><span class="badge" [class.ok]="drive.state === 'ok'" [class.bad]="drive.state !== 'ok'">{{ (drive.state === 'ok' ? 'drv.driveOk' : 'drv.driveBad') | t }}</span></td>
                          <td><div class="meter"><div class="progress" [class.warn]="fill(drive) >= 80 && fill(drive) < 90" [class.bad]="fill(drive) >= 90"><span [style.width.%]="fill(drive)"></span></div><span>{{ fill(drive) }}%</span></div></td>
                          <td class="num">{{ i18n.bytes(drive.availspace) }}</td>
                        </tr>
                      }
                    }
                  </tbody>
                </table>
              </div>
              @if (view.pool.cmdline) {
                <p class="muted" style="margin: var(--s3) 0 var(--s1)">{{ 'drv.commandLine' | t }}</p>
                <p class="cmd">{{ view.pool.cmdline }}</p>
              }
            </details>
          </section>
        } @empty {
          <div class="card empty"><p>{{ 'drv.empty' | t }}</p></div>
        }
      }
    </div>
  `,
})
export class DrivesPage implements OnInit, OnDestroy {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  protected readonly i18n = inject(I18n);

  private readonly pools = signal<PoolInfo[]>([]);
  private readonly info = signal<ServerInfo | null>(null);
  protected readonly loading = signal(true);
  private timer: ReturnType<typeof setInterval> | undefined;

  protected readonly views = computed<PoolView[]>(() => {
    const groups = groupDrives(this.info()?.servers ?? []);
    return this.pools().map((pool) => {
      const sets = groups
        .filter((group) => group.pool === pool.id)
        .map((group) => ({
          set: group.set,
          drives: group.drives,
          cells: group.drives.map<Cell>((drive) => ({
            label: String((drive.disk_index ?? 0) + 1),
            state: driveHealth(drive),
            fill: driveFill(drive),
            detail: this.i18n.t('ov.drives.detail', { endpoint: drive.endpoint, server: drive.server, state: drive.state, used: this.i18n.bytes(drive.totalspace - drive.availspace), total: this.i18n.bytes(drive.totalspace) }),
          })),
        }));
      const drives = sets.flatMap((set) => set.drives);
      const total = drives.reduce((sum, drive) => sum + drive.totalspace, 0);
      const used = drives.reduce((sum, drive) => sum + (drive.totalspace - drive.availspace), 0);
      return { pool, state: poolState(pool), total, used, fill: total > 0 ? Math.round((used / total) * 100) : 0, sets, driveCount: drives.length };
    });
  });

  ngOnInit(): void {
    void this.load();
    this.timer = setInterval(() => {
      if (this.views().some((view) => view.state === 'decommissioning')) {
        void this.load(true);
      }
    }, REFRESH_MS);
  }

  ngOnDestroy(): void {
    clearInterval(this.timer);
  }

  protected stateLabel(state: PoolState): string {
    return this.i18n.t(`drv.state.${state}`);
  }

  protected fill(drive: DriveInfo): number {
    return driveFill(drive);
  }

  protected moved(pool: PoolInfo): number {
    return movedPercent(pool);
  }

  protected async load(quiet = false): Promise<void> {
    this.loading.set(true);
    try {
      const [pools, info] = await Promise.all([this.admin.pools(), this.admin.info()]);
      this.pools.set(pools ?? []);
      this.info.set(info);
    } catch (error) {
      if (!quiet) {
        this.toasts.error(error);
      }
    } finally {
      this.loading.set(false);
    }
  }

  protected async retire(view: PoolView): Promise<void> {
    const pool = view.pool.id + 1;
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('drv.retire.title', { pool }),
      message: this.i18n.t('drv.retire.body'),
      confirm: this.i18n.t('drv.retire.confirm'),
      cancel: this.i18n.t('common.cancel'),
      danger: true,
      typeToConfirm: this.i18n.t('drv.pool', { pool }),
    });
    if (confirmed) {
      await this.run(() => this.admin.startDecommission(view.pool.id), this.i18n.t('drv.retire.started', { pool }));
    }
  }

  protected async cancel(view: PoolView): Promise<void> {
    const pool = view.pool.id + 1;
    const confirmed = await this.dialogs.confirm({
      title: this.i18n.t('drv.cancel.title', { pool }),
      message: this.i18n.t('drv.cancel.body'),
      confirm: this.i18n.t('drv.cancel.confirm'),
      cancel: this.i18n.t('common.cancel'),
    });
    if (confirmed) {
      await this.run(() => this.admin.cancelDecommission(view.pool.id), this.i18n.t('drv.cancel.done', { pool }));
    }
  }

  private async run(action: () => Promise<void>, done: string): Promise<void> {
    try {
      await action();
      this.toasts.success(done);
    } catch (error) {
      this.toasts.error(error);
    }
    await this.load();
  }
}
