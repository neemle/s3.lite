import { ChangeDetectionStrategy, Component, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AdminService, NewCredentials, ServiceAccount } from '../../core/admin.service';
import { formatDate } from '../../core/format';
import { SessionService } from '../../core/session.service';
import { ToastService } from '../../core/toast.service';

@Component({
  selector: 'app-service-accounts',
  imports: [FormsModule],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="page">
      <div class="page-head"><div class="grow"><h1>Service accounts</h1><p class="muted">Access keys that act for a user, with the same or a narrower policy.</p></div></div>

      <form class="card" (ngSubmit)="create()">
        <h2>New service account</h2>
        <div class="row">
          <input name="user" [(ngModel)]="user" placeholder="user" aria-label="User" autocomplete="off" />
          <input name="name" [(ngModel)]="name" placeholder="name (optional)" aria-label="Name" autocomplete="off" />
          <input name="description" [(ngModel)]="description" placeholder="description (optional)" aria-label="Description" autocomplete="off" />
          <button class="btn primary" type="submit" [disabled]="!user.trim()">Create</button>
        </div>
      </form>

      @if (created(); as credentials) {
        <div class="card" role="status">
          <h2>Created: copy the secret key now, it is not shown again</h2>
          <p>Access key <code>{{ credentials.accessKey }}</code></p>
          <p>Secret key <code>{{ credentials.secretKey }}</code></p>
          <button class="btn small" type="button" (click)="created.set(null)">Done</button>
        </div>
      }

      <div class="card">
        <form class="row" (ngSubmit)="load()">
          <label>Show the accounts of <input name="show" [(ngModel)]="show" placeholder="user" autocomplete="off" /></label>
          <button class="btn" type="submit">Show</button>
        </form>
      </div>

      @if (loading()) {
        <p class="muted"><span class="spinner"></span> Loading…</p>
      } @else if (accounts().length === 0) {
        <div class="card empty">No service accounts.</div>
      } @else {
        <table>
          <thead><tr><th>Access key</th><th>Name</th><th>User</th><th>Status</th><th>Expires</th><th></th></tr></thead>
          <tbody>
            @for (account of accounts(); track account.accessKey) {
              <tr>
                <td class="mono">{{ account.accessKey }}</td>
                <td>{{ account.name || '–' }} <span class="muted">{{ account.description }}</span></td>
                <td>{{ account.parentUser }}</td>
                <td><span class="badge" [class.ok]="account.accountStatus === 'on'" [class.bad]="account.accountStatus !== 'on'">{{ account.accountStatus }}</span></td>
                <td class="muted nowrap">{{ date(account.expiration) }}</td>
                <td class="actions"><button class="btn small danger" type="button" (click)="remove(account)">Delete</button></td>
              </tr>
            }
          </tbody>
        </table>
      }
    </div>
  `,
})
export class ServiceAccounts {
  private readonly admin = inject(AdminService);
  private readonly toasts = inject(ToastService);

  protected readonly accounts = signal<ServiceAccount[]>([]);
  protected readonly loading = signal(false);
  protected readonly created = signal<NewCredentials | null>(null);
  protected user = '';
  protected name = '';
  protected description = '';
  protected show = inject(SessionService).accessKey();
  protected readonly date = formatDate;

  constructor() {
    void this.load();
  }

  protected async load(): Promise<void> {
    this.loading.set(true);
    try {
      this.accounts.set(await this.admin.serviceAccounts(this.show.trim()));
    } catch (error) {
      this.toasts.error(error);
      this.accounts.set([]);
    } finally {
      this.loading.set(false);
    }
  }

  protected async create(): Promise<void> {
    try {
      this.created.set(await this.admin.addServiceAccount(this.user.trim(), this.name.trim(), this.description.trim()));
      this.show = this.user.trim();
      this.name = '';
      this.description = '';
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }

  protected async remove(account: ServiceAccount): Promise<void> {
    if (!confirm(`Delete the service account ${account.accessKey}?`)) {
      return;
    }
    try {
      await this.admin.removeServiceAccount(account.accessKey);
      this.toasts.success('Service account deleted');
      await this.load();
    } catch (error) {
      this.toasts.error(error);
    }
  }
}
