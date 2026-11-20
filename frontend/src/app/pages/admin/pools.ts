import { ChangeDetectionStrategy, Component, OnInit, inject, signal } from '@angular/core';
import { AdminService, PoolInfo } from '../../core/admin.service';
import { formatBytes, formatCount, formatDate, percent } from '../../core/format';
import { ToastService } from '../../core/toast.service';

@Component({
  selector: 'app-pools',
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head">
        <div class="grow"><h1>Pools</h1><p class="muted">The pools of drives, and the decommissioning of a pool.</p></div>
        <button class="btn" type="button" (click)="load()" [disabled]="loading()">Refresh</button>
      </div>
      @if (loading() && pools().length === 0) {
        <p class="muted"><span class="spinner"></span> Loading…</p>
      } @else {
        @for (pool of pools(); track pool.id) {
          <div class="card">
            <div class="row">
              <h2 class="grow">Pool {{ pool.id }} <span class="muted mono">{{ pool.cmdline }}</span></h2>
              <span class="badge" [class.ok]="state(pool) === 'in service'" [class.bad]="state(pool) === 'failed'">{{ state(pool) }}</span>
            </div>
            @if (pool.decommissionInfo; as info) {
              <div class="bar" role="img" [attr.aria-label]="'Used ' + share(pool) + ' percent'"><span [style.width.%]="share(pool)"></span></div>
              <p class="muted">{{ bytes(info.currentSize) }} used of {{ bytes(info.totalSize) }}. Updated {{ date(pool.lastUpdate) }}.</p>
              @if (isRunning(pool)) {
                <p>{{ count(info.objectsDecommissioned) }} objects moved so far.</p>
                <button class="btn danger" type="button" (click)="cancel(pool)">Cancel the decommission</button>
              } @else {
                <button class="btn danger" type="button" (click)="start(pool)" [disabled]="pools().length < 2" [title]="pools().length < 2 ? 'The only pool cannot be decommissioned' : ''">Decommission</button>
              }
            }
          </div>
        } @empty {
          <div class="card empty">No pools.</div>
        }
      }
    </div>
  `,
})
export class Pools implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);

  protected readonly pools = signal<PoolInfo[]>([]);
  protected readonly loading = signal(true);
  protected readonly bytes = formatBytes;
  protected readonly count = formatCount;
  protected readonly date = formatDate;

  ngOnInit(): void {
    void this.load();
  }

  protected share(pool: PoolInfo): number {
    return percent(pool.decommissionInfo?.currentSize ?? 0, pool.decommissionInfo?.totalSize ?? 0);
  }

  protected isRunning(pool: PoolInfo): boolean {
    const info = pool.decommissionInfo;
    return !!info && !info.complete && !info.failed && !info.canceled && !!info.startTime && !info.startTime.startsWith('0001');
  }

  protected state(pool: PoolInfo): string {
    const info = pool.decommissionInfo;
    if (!info) {
      return 'in service';
    }
    if (info.complete) {
      return 'decommissioned';
    }
    if (info.failed) {
      return 'failed';
    }
    return this.isRunning(pool) ? 'decommissioning' : 'in service';
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      this.pools.set((await this.admin.pools()) ?? []);
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected async start(pool: PoolInfo): Promise<void> {
    if (!confirm(`Decommission pool ${pool.id} (${pool.cmdline})? Its objects are moved to the other pools and the pool stops taking writes.`)) {
      return;
    }
    await this.run(() => this.admin.startDecommission(pool.id), `Decommission of pool ${pool.id} started`);
  }

  protected async cancel(pool: PoolInfo): Promise<void> {
    if (!confirm(`Cancel the decommission of pool ${pool.id}?`)) {
      return;
    }
    await this.run(() => this.admin.cancelDecommission(pool.id), `Decommission of pool ${pool.id} canceled`);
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
