import { ChangeDetectionStrategy, Component, OnInit, inject, signal } from '@angular/core';
import { AdminService, DataUsage, DriveInfo, ServerInfo } from '../../core/admin.service';
import { formatBytes, formatCount, formatDate, percent } from '../../core/format';
import { ToastService } from '../../core/toast.service';

@Component({
  selector: 'app-dashboard',
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head">
        <div class="grow"><h1>Dashboard</h1><p class="muted">The state of the deployment.</p></div>
        <button class="btn" type="button" (click)="load()" [disabled]="loading()">Refresh</button>
      </div>
      @if (info(); as info) {
        <div class="cards">
          <div class="card"><div class="stat-label">Status</div><div class="stat" [class.ok]="info.mode === 'online'" [class.bad]="info.mode !== 'online'">{{ info.mode }}</div></div>
          <div class="card"><div class="stat-label">Drives online</div><div class="stat">{{ info.backend.onlineDisks ?? 0 }}<span class="muted"> / {{ (info.backend.onlineDisks ?? 0) + (info.backend.offlineDisks ?? 0) }}</span></div></div>
          <div class="card"><div class="stat-label">Buckets</div><div class="stat">{{ count(info.buckets.count) }}</div></div>
          <div class="card"><div class="stat-label">Objects</div><div class="stat">{{ count(info.objects.count) }}</div><div class="muted">{{ count(info.versions.count) }} versions</div></div>
          <div class="card"><div class="stat-label">Used</div><div class="stat">{{ bytes(usage()?.objectsTotalSize ?? info.usage.size) }}</div><div class="muted">of the objects</div></div>
        </div>

        <div class="card">
          <h2>Deployment</h2>
          <p class="mono">{{ info.deploymentID }}</p>
          <p class="muted">
            {{ info.backend.backendType }}, {{ info.backend.totalSets?.length ?? 0 }} pool(s), parity {{ info.backend.standardSCParity ?? '–' }} (reduced redundancy {{ info.backend.rrSCParity ?? '–' }}).
            @if (usage(); as usage) { Usage scanned {{ date(usage.lastUpdate) }}. }
          </p>
        </div>

        @for (server of info.servers ?? []; track server.endpoint) {
          <div class="card">
            <div class="row"><h2 class="grow">{{ server.endpoint }}</h2><span class="badge" [class.ok]="server.state === 'online'" [class.bad]="server.state !== 'online'">{{ server.state }}</span></div>
            <p class="muted">{{ server.version }}</p>
            @if (server.drives?.length) {
              <table>
                <thead><tr><th>Drive</th><th>State</th><th>Used</th><th class="right">Free</th><th class="right">Total</th></tr></thead>
                <tbody>
                  @for (drive of server.drives; track drive.endpoint) {
                    <tr>
                      <td class="mono">{{ drive.endpoint }}</td>
                      <td><span class="badge" [class.ok]="drive.state === 'ok'" [class.bad]="drive.state !== 'ok'">{{ drive.state }}</span></td>
                      <td><div class="bar"><span [style.width.%]="used(drive)"></span></div></td>
                      <td class="right nowrap">{{ bytes(drive.availspace) }}</td>
                      <td class="right nowrap">{{ bytes(drive.totalspace) }}</td>
                    </tr>
                  }
                </tbody>
              </table>
            }
          </div>
        }

        @if (sizes().length) {
          <div class="card">
            <h2>Buckets by size</h2>
            <table>
              <thead><tr><th>Bucket</th><th class="right">Size</th></tr></thead>
              <tbody>
                @for (entry of sizes(); track entry[0]) {
                  <tr><td>{{ entry[0] }}</td><td class="right">{{ bytes(entry[1]) }}</td></tr>
                }
              </tbody>
            </table>
          </div>
        }
      } @else if (loading()) {
        <p class="muted"><span class="spinner"></span> Loading…</p>
      }
    </div>
  `,
})
export class Dashboard implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);

  protected readonly info = signal<ServerInfo | null>(null);
  protected readonly usage = signal<DataUsage | null>(null);
  protected readonly sizes = signal<[string, number][]>([]);
  protected readonly loading = signal(true);
  protected readonly bytes = formatBytes;
  protected readonly count = formatCount;
  protected readonly date = formatDate;

  ngOnInit(): void {
    void this.load();
  }

  protected used(drive: DriveInfo): number {
    return percent(drive.totalspace - drive.availspace, drive.totalspace);
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      const [info, usage] = await Promise.all([this.admin.info(), this.admin.usage()]);
      this.info.set(info);
      this.usage.set(usage);
      this.sizes.set(Object.entries(usage.bucketsSizes ?? {}).sort((a, b) => b[1] - a[1]));
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }
}
