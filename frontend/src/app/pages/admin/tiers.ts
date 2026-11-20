import { ChangeDetectionStrategy, Component, OnInit, inject, signal } from '@angular/core';
import { AdminService } from '../../core/admin.service';
import { ToastService } from '../../core/toast.service';

type Tier = { name: string; type?: string; [key: string]: unknown };

@Component({
  selector: 'app-tiers',
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head"><div class="grow"><h1>Tiers</h1><p class="muted">Remote storage that lifecycle rules move objects to. A tier is added with the REST API (<code>PUT /api/v1/tiers</code>).</p></div></div>
      @if (loading()) {
        <p class="muted"><span class="spinner"></span> Loading…</p>
      } @else if (tiers().length === 0) {
        <div class="card empty">No tiers.</div>
      } @else {
        <table>
          <thead><tr><th>Name</th><th>Type</th><th>Endpoint</th><th></th></tr></thead>
          <tbody>
            @for (tier of tiers(); track tier.name) {
              <tr>
                <td class="mono">{{ tier.name }}</td>
                <td>{{ tier.type || '–' }}</td>
                <td class="muted">{{ endpoint(tier) }}</td>
                <td class="actions"><button class="btn small danger" type="button" (click)="remove(tier)">Delete</button></td>
              </tr>
            }
          </tbody>
        </table>
      }
    </div>
  `,
})
export class Tiers implements OnInit {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);

  protected readonly tiers = signal<Tier[]>([]);
  protected readonly loading = signal(true);

  ngOnInit(): void {
    void this.load();
  }

  /** The place a tier points at, whatever the kind of the tier calls it. */
  protected endpoint(tier: Tier): string {
    for (const value of Object.values(tier)) {
      if (value && typeof value === 'object') {
        const settings = value as { endpoint?: string; bucket?: string };
        const place = [settings.endpoint, settings.bucket].filter(Boolean).join(' / ');
        if (place) {
          return place;
        }
      }
    }
    return '–';
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      this.tiers.set((await this.admin.tiers()) ?? []);
    } catch (error) {
      this.toasts.error(error);
    } finally {
      this.loading.set(false);
    }
  }

  protected async remove(tier: Tier): Promise<void> {
    if (!confirm(`Delete the tier ${tier.name}? It must hold no objects.`)) {
      return;
    }
    try {
      await this.admin.removeTier(tier.name);
      this.toasts.success(`Tier ${tier.name} deleted`);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
