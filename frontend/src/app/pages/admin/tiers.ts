import { ChangeDetectionStrategy, Component, OnInit, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, TierBackend, TierConfig, TierForm, TierKind, tierConfig } from '../../core/admin.service';
import { ToastService } from '../../core/toast.service';

const EMPTY: TierForm = { kind: 's3', name: '', endpoint: '', accessKey: '', secretKey: '', accountName: '', accountKey: '', credentials: '', bucket: '', prefix: '', region: '', storageClass: '' };

/** The settings of a tier, under the key of its type. */
export function backendOf(tier: TierConfig): TierBackend | undefined {
  return tier.S3 ?? tier.Azure ?? tier.GCS;
}

/** The place a tier points at: the endpoint and the bucket, or only the bucket for a cloud with a fixed address. */
export function placeOf(tier: TierConfig): string {
  const backend = backendOf(tier);
  const place = [backend?.Endpoint, backend?.Bucket].filter(Boolean).join(' / ');
  return place || '–';
}

@Component({
  selector: 'app-tiers',
  imports: [FormsModule],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head"><div class="grow"><h1>Tiers</h1><p class="muted">Remote storage that lifecycle rules move objects to.</p></div></div>

      <form class="card" (ngSubmit)="add()">
        <h2>New tier</h2>
        <div class="row">
          <label class="field"><span>Type</span>
            <select name="kind" [ngModel]="form.kind" (ngModelChange)="form.kind = $event">
              <option value="s3">S3 compatible</option>
              <option value="azure">Azure Blob Storage</option>
              <option value="gcs">Google Cloud Storage</option>
            </select>
          </label>
          <label class="field"><span>Name (capital letters)</span><input name="name" [(ngModel)]="form.name" autocomplete="off" /></label>
          <label class="field"><span>Endpoint</span><input name="endpoint" [(ngModel)]="form.endpoint" placeholder="https://storage.example.com" autocomplete="off" /></label>
          <label class="field"><span>Bucket</span><input name="bucket" [(ngModel)]="form.bucket" autocomplete="off" /></label>
        </div>
        @if (form.kind === 's3') {
          <div class="row">
            <label class="field"><span>Access key</span><input name="accessKey" [(ngModel)]="form.accessKey" autocomplete="off" /></label>
            <label class="field"><span>Secret key</span><input name="secretKey" type="password" [(ngModel)]="form.secretKey" autocomplete="new-password" /></label>
          </div>
        } @else if (form.kind === 'azure') {
          <div class="row">
            <label class="field"><span>Account name</span><input name="accountName" [(ngModel)]="form.accountName" autocomplete="off" /></label>
            <label class="field"><span>Account key</span><input name="accountKey" type="password" [(ngModel)]="form.accountKey" autocomplete="new-password" /></label>
          </div>
        } @else {
          <label class="field"><span>Credentials (the text of the credentials file)</span><textarea name="credentials" [(ngModel)]="form.credentials" spellcheck="false" rows="4"></textarea></label>
        }
        <div class="row">
          <label class="field"><span>Prefix</span><input name="prefix" [(ngModel)]="form.prefix" autocomplete="off" /></label>
          <label class="field"><span>Region</span><input name="region" [(ngModel)]="form.region" autocomplete="off" /></label>
          <label class="field"><span>Storage class</span><input name="storageClass" [(ngModel)]="form.storageClass" autocomplete="off" /></label>
        </div>
        @if (problem()) { <p class="bad" role="alert">{{ problem() }}</p> }
        <button class="btn primary" type="submit" [disabled]="!form.name.trim() || !form.bucket.trim() || busy()">Add tier</button>
      </form>

      @if (loading()) {
        <p class="muted"><span class="spinner"></span> Loading…</p>
      } @else if (tiers().length === 0) {
        <div class="card empty">No tiers.</div>
      } @else {
        <table>
          <thead><tr><th>Name</th><th>Type</th><th>Where</th><th>Prefix</th><th></th></tr></thead>
          <tbody>
            @for (tier of tiers(); track tier.Name) {
              <tr>
                <td class="mono">{{ tier.Name }}</td>
                <td>{{ tier.Type }}</td>
                <td class="muted">{{ place(tier) }}</td>
                <td class="muted">{{ backend(tier)?.Prefix || '–' }}</td>
                <td class="actions">
                  <button class="btn small" type="button" (click)="verify(tier)">Verify</button>
                  <button class="btn small danger" type="button" (click)="remove(tier)">Delete</button>
                </td>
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

  protected readonly tiers = signal<TierConfig[]>([]);
  protected readonly loading = signal(true);
  protected readonly busy = signal(false);
  protected readonly problem = signal('');
  protected form: TierForm = { ...EMPTY };
  protected readonly place = placeOf;
  protected readonly backend = backendOf;

  ngOnInit(): void {
    void this.load();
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

  protected async add(): Promise<void> {
    this.busy.set(true);
    this.problem.set('');
    try {
      await this.admin.addTier(tierConfig(this.form));
      this.toasts.success(`Tier ${this.form.name.trim()} added`);
      this.form = { ...EMPTY, kind: this.form.kind as TierKind };
      await this.load();
    } catch (error) {
      this.problem.set(error instanceof Error ? error.message : String(error));
    } finally {
      this.busy.set(false);
    }
  }

  protected async verify(tier: TierConfig): Promise<void> {
    try {
      await this.admin.verifyTier(tier.Name);
      this.toasts.success(`Tier ${tier.Name} is reachable`);
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected async remove(tier: TierConfig): Promise<void> {
    if (!confirm(`Delete the tier ${tier.Name}? It must hold no objects.`)) {
      return;
    }
    try {
      await this.admin.removeTier(tier.Name);
      this.toasts.success(`Tier ${tier.Name} deleted`);
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
