import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
} from '@angular/core';
import {
  MatSidenav,
  MatSidenavContainer,
  MatSidenavContent,
} from '@angular/material/sidenav';
import { RouterOutlet } from '@angular/router';
import { SessionStore } from '../../../core/auth/session-store';
import { LayoutState } from '../../../core/layout/layout-state';
import { AppHeader } from '../app-header/app-header';
import { NavMenu } from '../nav-menu/nav-menu';
import { RestartBanner } from '../restart-banner/restart-banner';

/** Frame of every authenticated page: header, permission-filtered navigation, restart banner. */
@Component({
  selector: 'app-shell-layout',
  imports: [
    AppHeader,
    MatSidenav,
    MatSidenavContainer,
    MatSidenavContent,
    NavMenu,
    RestartBanner,
    RouterOutlet,
  ],
  templateUrl: './shell-layout.html',
  styleUrl: './shell-layout.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ShellLayout {
  protected readonly layout = inject(LayoutState);
  private readonly session = inject(SessionStore);

  protected readonly showMenu = computed(() => {
    const features = this.session.features();
    return !features.hideMenu && !features.objectBrowserOnly;
  });
}
