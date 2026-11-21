import { ChangeDetectionStrategy, Component, OnDestroy, OnInit, computed, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { AdminService, DataUsage, ServerInfo } from '../core/admin.service';
import { I18n, TranslatePipe } from '../core/i18n';
import { ToastService } from '../core/toast.service';
import { Bar, Bars, Cell, Cells, Columns, Donut, Slice } from '../shared/charts';
import { Icon } from '../shared/icon';
import { driveFill, driveHealth, groupDrives, sizeDistribution } from './usage';

const TOP_BUCKETS = 6;
const REFRESH_MS = 30_000;

/** The first page of the administration area: is the storage healthy, how full is it, and where the data is. */
@Component({
  selector: 'app-overview-page',
  imports: [Bars, Cells, Columns, Donut, Icon, RouterLink, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .health { display: flex; align-items: center; gap: var(--s4); padding: var(--s4) var(--s5); border-radius: var(--r-md); border: 1px solid; }
    .health.ok { background: var(--ok-soft); border-color: color-mix(in srgb, var(--ok) 35%, transparent); color: var(--ok); }
    .health.warn { background: var(--warn-soft); border-color: color-mix(in srgb, var(--warn) 40%, transparent); color: var(--warn); }
    .health.bad { background: var(--bad-soft); border-color: color-mix(in srgb, var(--bad) 40%, transparent); color: var(--bad); }
    .health .text { flex: 1; min-width: 0; }
    .health strong { display: block; font-size: var(--fs-lg); }
    .health p { color: var(--text); margin-top: 2px; }
    .kpis { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 13rem), 1fr)); gap: var(--s4); }
    .kpi .label { color: var(--text-2); font-size: var(--fs-sm); font-weight: 500; }
    .kpi .value { font-size: var(--fs-kpi); font-weight: 650; line-height: 1.1; font-variant-numeric: tabular-nums; margin-top: var(--s1); }
    .kpi .sub { color: var(--text-2); font-size: var(--fs-sm); margin-top: var(--s1); }
    .group + .group { margin-top: var(--s4); }
    .group h3 { font-size: var(--fs-sm); color: var(--text-2); font-weight: 600; margin-bottom: var(--s2); }
    .legend { color: var(--text-3); font-size: var(--fs-xs); margin-top: var(--s3); }
    .servers { display: grid; gap: var(--s3); }
    .server { display: flex; align-items: center; gap: var(--s3); flex-wrap: wrap; }
    .server .name { font-weight: 600; flex: 1; min-width: 8rem; }
    .server .meta { color: var(--text-2); font-size: var(--fs-sm); }
    dl { display: grid; grid-template-columns: max-content 1fr; gap: var(--s2) var(--s5); margin: 0; }
    dt { color: var(--text-2); }
    dd { margin: 0; overflow-wrap: anywhere; }
    dd.mono { font-size: var(--fs-sm); }
    .skeleton.tall { height: 11rem; border-radius: var(--r-md); }
    .stamp { color: var(--text-3); font-size: var(--fs-sm); }
  `,
  template: `
    <div class="page">
      <div class="page-head">
        <div>
          <h1>{{ 'ov.title' | t }}</h1>
          <p>{{ 'ov.subtitle' | t }}</p>
        </div>
        <div class="row">
          @if (updated()) {
            <span class="stamp">{{ 'ov.updated' | t: { time: ago() } }}</span>
          }
          <button type="button" class="btn" (click)="load()" [disabled]="loading()">
            <app-icon name="refresh" [size]="16" />{{ 'common.refresh' | t }}
          </button>
        </div>
      </div>

      @if (!info()) {
        @if (failed()) {
          <div class="card empty"><p>{{ 'ov.load.failed' | t }}</p><button type="button" class="btn" (click)="load()">{{ 'common.tryAgain' | t }}</button></div>
        } @else {
          <div class="kpis"><span class="skeleton tall"></span><span class="skeleton tall"></span><span class="skeleton tall"></span><span class="skeleton tall"></span></div>
        }
      } @else {
        <div class="health" [class]="'health ' + health().level" role="status">
          <app-icon [name]="health().level === 'ok' ? 'check-circle' : 'alert'" [size]="28" />
          <div class="text">
            <strong>{{ health().title }}</strong>
            <p>{{ health().detail }}</p>
          </div>
          @if (health().level !== 'ok') {
            <a class="btn" routerLink="../drives">{{ 'ov.health.look' | t }}</a>
          }
        </div>

        <div class="kpis">
          <div class="card kpi">
            <div class="label">{{ 'ov.kpi.used' | t }}</div>
            <div class="value">{{ i18n.bytes(usedBytes()) }}</div>
            <div class="sub">{{ 'ov.kpi.usedOf' | t: { total: i18n.bytes(capacity().total) } }}</div>
          </div>
          <div class="card kpi">
            <div class="label">{{ 'ov.kpi.buckets' | t }}</div>
            <div class="value">{{ i18n.number(info()!.buckets.count) }}</div>
            <div class="sub"><a routerLink="../buckets">{{ 'ov.buckets.all' | t }}</a></div>
          </div>
          <div class="card kpi">
            <div class="label">{{ 'ov.kpi.objects' | t }}</div>
            <div class="value">{{ i18n.number(info()!.objects.count) }}</div>
            @if (info()!.versions.count > 0) {
              <div class="sub">{{ 'ov.kpi.versions' | t: { count: info()!.versions.count } }}</div>
            }
          </div>
          <div class="card kpi">
            <div class="label">{{ 'ov.kpi.drives' | t }}</div>
            <div class="value">{{ online() }}<span class="muted"> / {{ totalDrives() }}</span></div>
          </div>
        </div>

        <div class="grid cols-2">
          <section class="card">
            <div class="card-head"><div><h2>{{ 'ov.capacity.title' | t }}</h2><p>{{ 'ov.capacity.hint' | t }}</p></div></div>
            <app-donut [slices]="capacitySlices()" [centerValue]="capacity().percent + '%'" [centerLabel]="'ov.capacity.full' | t" />
          </section>

          <section class="card">
            <div class="card-head"><div><h2>{{ 'ov.buckets.title' | t }}</h2><p>{{ 'ov.buckets.hint' | t }}</p></div></div>
            @if (bucketBars().length === 0) {
              <p class="muted">{{ 'ov.buckets.empty' | t }}</p>
            } @else {
              <app-bars [items]="bucketBars()" />
            }
          </section>
        </div>

        <section class="card">
          <div class="card-head"><div><h2>{{ 'ov.sizes.title' | t }}</h2><p>{{ 'ov.sizes.hint' | t }}</p></div></div>
          <app-columns [items]="sizeColumns()" />
        </section>

        <section class="card">
          <div class="card-head"><div><h2>{{ 'ov.drives.title' | t }}</h2><p>{{ 'ov.drives.hint' | t }}</p></div></div>
          @for (group of driveGroups(); track group.pool + '/' + group.set) {
            <div class="group">
              <h3>{{ 'ov.drives.pool' | t: { pool: group.pool + 1 } }} · {{ 'ov.drives.set' | t: { set: group.set + 1 } }}</h3>
              <app-cells [items]="group.cells" />
            </div>
          }
          <p class="legend">{{ 'ov.drives.legend' | t }}</p>
        </section>

        <div class="grid cols-2">
          <section class="card">
            <div class="card-head"><h2>{{ 'ov.servers.title' | t }}</h2></div>
            <div class="servers">
              @for (server of info()!.servers ?? []; track server.endpoint) {
                <div class="server">
                  <span class="name">{{ server.endpoint }}</span>
                  <span class="badge" [class.ok]="server.state === 'online'" [class.bad]="server.state !== 'online'">{{ (server.state === 'online' ? 'ov.servers.online' : 'ov.servers.offline') | t }}</span>
                  @if (server.uptime) {
                    <span class="meta">{{ 'ov.servers.uptime' | t: { time: i18n.duration(server.uptime) } }}</span>
                  }
                  <span class="meta mono">{{ server.version }}</span>
                </div>
              }
            </div>
          </section>

          <section class="card">
            <div class="card-head"><h2>{{ 'ov.about.title' | t }}</h2></div>
            <dl>
              <dt>{{ 'ov.about.id' | t }}</dt>
              <dd class="mono">{{ info()!.deploymentID }}</dd>
              <dt>{{ 'ov.about.mode' | t }}</dt>
              <dd>{{ layout().name }}</dd>
              @if (layout().sets) {
                <dt>{{ 'ov.about.sets' | t }}</dt>
                <dd>{{ layout().sets }}</dd>
                <dt>{{ 'ov.about.tolerance' | t }}</dt>
                <dd>{{ layout().tolerance }}</dd>
              }
            </dl>
            <p class="muted" style="margin-top: var(--s3)">
              @if (usage()?.lastUpdate) {
                {{ 'ov.about.scanned' | t: { time: i18n.ago(usage()!.lastUpdate) } }}
              } @else {
                {{ 'ov.about.notScanned' | t }}
              }
            </p>
          </section>
        </div>
      }
    </div>
  `,
})
export class OverviewPage implements OnInit, OnDestroy {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);
  protected readonly i18n = inject(I18n);

  protected readonly info = signal<ServerInfo | null>(null);
  protected readonly usage = signal<DataUsage | null>(null);
  protected readonly loading = signal(false);
  protected readonly failed = signal(false);
  protected readonly updated = signal<number | null>(null);
  private readonly now = signal(Date.now());
  private timer: ReturnType<typeof setInterval> | undefined;

  protected readonly drives = computed(() => (this.info()?.servers ?? []).flatMap((server) => server.drives ?? []));
  protected readonly totalDrives = computed(() => this.drives().length || (this.info()?.backend.onlineDisks ?? 0) + (this.info()?.backend.offlineDisks ?? 0));
  protected readonly online = computed(() => this.info()?.backend.onlineDisks ?? this.drives().filter((drive) => drive.state === 'ok').length);
  protected readonly ago = computed(() => this.i18n.ago(new Date(this.updated() ?? 0), this.now()));

  protected readonly capacity = computed(() => {
    const total = this.drives().reduce((sum, drive) => sum + drive.totalspace, 0);
    const free = this.drives().reduce((sum, drive) => sum + drive.availspace, 0);
    return { total, free, used: total - free, percent: total > 0 ? Math.round(((total - free) / total) * 100) : 0 };
  });

  /** What the objects take, as the usage scan counted it; the space on the drives when the scan has not run yet. */
  protected readonly usedBytes = computed(() => this.usage()?.objectsTotalSize ?? this.info()?.usage.size ?? 0);

  protected readonly capacitySlices = computed<Slice[]>(() => [
    { label: this.i18n.t('ov.capacity.used'), value: this.capacity().used, text: this.i18n.bytes(this.capacity().used), color: 'var(--c1)' },
    { label: this.i18n.t('ov.capacity.free'), value: this.capacity().free, text: this.i18n.bytes(this.capacity().free), color: 'var(--c3)' },
  ]);

  protected readonly health = computed(() => {
    const info = this.info();
    const broken = this.totalDrives() - this.online();
    if (info && info.mode !== 'online') {
      return { level: 'bad', title: this.i18n.t('ov.health.down'), detail: this.i18n.t('ov.health.downDetail', { mode: info.mode }) };
    }
    if (broken > 0) {
      return { level: 'warn', title: this.i18n.t('ov.health.degraded'), detail: this.i18n.t('ov.health.degradedDetail', { count: broken }) };
    }
    return { level: 'ok', title: this.i18n.t('ov.health.ok'), detail: this.i18n.t('ov.health.okDetail', { drives: this.totalDrives() }) };
  });

  protected readonly bucketBars = computed<Bar[]>(() => {
    const usage = this.usage();
    const entries = Object.entries(usage?.bucketsSizes ?? {}).sort((a, b) => b[1] - a[1]);
    const info = usage?.bucketsUsageInfo ?? {};
    const bars: Bar[] = entries.slice(0, TOP_BUCKETS).map(([name, size]) => ({ label: name, value: size, text: this.i18n.bytes(size), note: info[name] ? this.i18n.t('ov.buckets.objects', { count: info[name].objectsCount }) : undefined }));
    const rest = entries.slice(TOP_BUCKETS);
    if (rest.length > 0) {
      const size = rest.reduce((sum, entry) => sum + entry[1], 0);
      bars.push({ label: this.i18n.t('ov.buckets.others', { count: rest.length }), value: size, text: this.i18n.bytes(size) });
    }
    return bars;
  });

  protected readonly sizeColumns = computed(() => sizeDistribution(this.usage()).map((range) => ({ label: this.i18n.t(range.label), value: range.value })));

  protected readonly driveGroups = computed(() =>
    groupDrives(this.info()?.servers ?? []).map((group) => ({
      pool: group.pool,
      set: group.set,
      cells: group.drives.map<Cell>((drive) => ({
        label: String((drive.disk_index ?? 0) + 1),
        state: driveHealth(drive),
        fill: driveFill(drive),
        detail: this.i18n.t('ov.drives.detail', { endpoint: drive.endpoint, server: drive.server, state: drive.state, used: this.i18n.bytes(drive.totalspace - drive.availspace), total: this.i18n.bytes(drive.totalspace) }),
      })),
    })),
  );

  protected readonly layout = computed(() => {
    const backend = this.info()?.backend;
    if (!backend) {
      return { name: '', sets: '', tolerance: '' };
    }
    if (backend.backendType !== 'Erasure') {
      return { name: backend.backendType, sets: '', tolerance: '' };
    }
    const sets = (backend.totalSets ?? []).reduce((sum, count) => sum + count, 0);
    return {
      name: this.i18n.t('ov.about.erasure'),
      sets: this.i18n.t('ov.about.setsValue', { sets, drives: backend.totalDrivesPerSet?.[0] ?? '–' }),
      tolerance: this.i18n.t('ov.about.toleranceValue', { count: backend.standardSCParity ?? 0 }),
    };
  });

  ngOnInit(): void {
    void this.load();
    this.timer = setInterval(() => {
      this.now.set(Date.now());
      void this.load(true);
    }, REFRESH_MS);
  }

  ngOnDestroy(): void {
    clearInterval(this.timer);
  }

  protected async load(quiet = false): Promise<void> {
    this.loading.set(true);
    try {
      const [info, usage] = await Promise.all([this.admin.info(), this.admin.usage()]);
      this.info.set(info);
      this.usage.set(usage);
      this.updated.set(Date.now());
      this.now.set(Date.now());
      this.failed.set(false);
    } catch (error) {
      if (!quiet || !this.info()) {
        this.failed.set(!this.info());
        this.toasts.error(error);
      }
    } finally {
      this.loading.set(false);
    }
  }
}
