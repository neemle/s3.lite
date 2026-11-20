import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { SessionService } from '../core/session.service';
import { ToastService } from '../core/toast.service';

interface NavItem {
  label: string;
  path: string;
}

@Component({
  selector: 'app-shell',
  imports: [RouterLink, RouterLinkActive, RouterOutlet],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <div class="layout">
      <nav aria-label="Main">
        <a class="brand" routerLink="/">s3.lite</a>
        <h2>Objects</h2>
        @for (item of objects; track item.path) {
          <a [routerLink]="item.path" routerLinkActive="active">{{ item.label }}</a>
        }
        <h2>Administration</h2>
        @for (item of admin; track item.path) {
          <a [routerLink]="item.path" routerLinkActive="active">{{ item.label }}</a>
        }
        <div class="grow"></div>
        <div class="who muted">{{ session.accessKey() }}</div>
        <button class="btn small" type="button" (click)="signOut()">Sign out</button>
      </nav>
      <section class="content"><router-outlet /></section>
    </div>
    <div class="toasts" aria-live="polite">
      @for (toast of toasts.toasts(); track toast.id) {
        <div class="toast" [class.error]="toast.kind === 'error'" [class.success]="toast.kind === 'success'" (click)="toasts.dismiss(toast.id)">{{ toast.text }}</div>
      }
    </div>
  `,
  styles: `
    .layout { display: grid; grid-template-columns: 220px 1fr; min-height: 100vh; }
    nav { display: flex; flex-direction: column; gap: 2px; padding: 16px 12px; background: var(--surface); border-right: 1px solid var(--border); position: sticky; top: 0; height: 100vh; overflow-y: auto; }
    nav h2 { margin: 16px 8px 4px; font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--muted); }
    nav a { padding: 6px 10px; border-radius: var(--radius); color: var(--text); }
    nav a:hover { background: var(--surface-2); text-decoration: none; }
    nav a.active { background: var(--accent); color: var(--accent-text); }
    nav .brand { font-size: 18px; font-weight: 700; padding: 4px 10px 8px; }
    .grow { flex: 1; }
    .who { padding: 8px; word-break: break-all; font-size: 12px; }
    .content { min-width: 0; }
    @media (max-width: 720px) {
      .layout { grid-template-columns: 1fr; }
      nav { position: static; height: auto; flex-direction: row; flex-wrap: wrap; align-items: center; }
      nav h2 { display: none; }
      .grow { display: none; }
    }
  `,
})
export class Shell {
  protected readonly session = inject(SessionService);
  protected readonly toasts = inject(ToastService);
  private readonly router = inject(Router);

  protected readonly objects: NavItem[] = [{ label: 'Buckets', path: '/objects' }];
  protected readonly admin: NavItem[] = [
    { label: 'Dashboard', path: '/admin/dashboard' },
    { label: 'Users', path: '/admin/users' },
    { label: 'Groups', path: '/admin/groups' },
    { label: 'Policies', path: '/admin/policies' },
    { label: 'Service accounts', path: '/admin/service-accounts' },
    { label: 'Pools', path: '/admin/pools' },
    { label: 'Tiers', path: '/admin/tiers' },
    { label: 'Configuration', path: '/admin/config' },
  ];

  protected async signOut(): Promise<void> {
    this.session.signOut();
    await this.router.navigateByUrl('/login');
  }
}
