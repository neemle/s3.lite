import { ChangeDetectionStrategy, Component, computed, inject, input } from '@angular/core';
import { Router, RouterLink } from '@angular/router';
import { AccessService } from '../core/access.service';
import { TranslatePipe } from '../core/i18n';
import { SessionService } from '../core/session.service';
import { Dropdown } from '../shared/dropdown';
import { Icon } from '../shared/icon';

/** The account of the signed in user: who they are, the other area of the console, and the way out. */
@Component({
  selector: 'app-user-menu',
  imports: [Dropdown, Icon, RouterLink, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    .avatar { display: inline-grid; place-items: center; width: 1.75rem; height: 1.75rem; border-radius: 50%; background: var(--accent-soft); color: var(--accent); font-weight: 650; font-size: var(--fs-sm); text-transform: uppercase; }
    .who { max-width: 10rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    @media (max-width: 720px) { .who { display: none; } }
  `,
  template: `
    <app-dropdown [label]="'user.account' | t">
      <ng-container trigger>
        <span class="avatar">{{ initial() }}</span><span class="who">{{ session.accessKey() }}</span><app-icon name="chevron-down" [size]="14" />
      </ng-container>
      @if (area() === 'files' && access.isAdmin()) {
        <a routerLink="/admin"><app-icon name="sliders" [size]="16" />{{ 'user.admin' | t }}</a>
      }
      @if (area() === 'admin') {
        <a routerLink="/files"><app-icon name="folder" [size]="16" />{{ 'admin.backToFiles' | t }}</a>
      }
      <div class="sep"></div>
      <button type="button" (click)="signOut()"><app-icon name="logout" [size]="16" />{{ 'user.signOut' | t }}</button>
    </app-dropdown>
  `,
})
export class UserMenu {
  /** The area the menu is shown in: it offers the other one. */
  readonly area = input.required<'files' | 'admin'>();
  protected readonly session = inject(SessionService);
  protected readonly access = inject(AccessService);
  private readonly router = inject(Router);
  protected readonly initial = computed(() => (this.session.accessKey() || '?').charAt(0));

  protected async signOut(): Promise<void> {
    this.session.signOut();
    this.access.reset();
    await this.router.navigateByUrl('/login');
  }
}
