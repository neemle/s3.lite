import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
} from '@angular/core';
import { MatIcon } from '@angular/material/icon';
import {
  MatListItem,
  MatListItemIcon,
  MatNavList,
} from '@angular/material/list';
import { RouterLink, RouterLinkActive } from '@angular/router';
import { SessionStore } from '../../../core/auth/session-store';
import { PermissionService } from '../../../core/permissions/permission.service';
import { CONSOLE_UI_RESOURCE } from '../../../core/permissions/scopes';
import { MENU } from './menu.config';
import { visibleMenu } from './visible-menu';

@Component({
  selector: 'app-nav-menu',
  imports: [
    MatIcon,
    MatListItem,
    MatListItemIcon,
    MatNavList,
    RouterLink,
    RouterLinkActive,
  ],
  templateUrl: './nav-menu.html',
  styleUrl: './nav-menu.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class NavMenu {
  private readonly session = inject(SessionStore);
  private readonly permissions = inject(PermissionService);

  protected readonly groups = computed(() =>
    visibleMenu(MENU, this.session.features(), (scopes) =>
      this.permissions.has(CONSOLE_UI_RESOURCE, scopes),
    ),
  );
}
