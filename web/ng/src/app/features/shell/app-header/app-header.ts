import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { MatIconButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatToolbar } from '@angular/material/toolbar';
import { RouterLink } from '@angular/router';
import { SessionStore } from '../../../core/auth/session-store';
import { LayoutState } from '../../../core/layout/layout-state';
import { ThemeToggle } from '../theme-toggle/theme-toggle';

@Component({
  selector: 'app-header',
  imports: [MatIcon, MatIconButton, MatToolbar, RouterLink, ThemeToggle],
  templateUrl: './app-header.html',
  styleUrl: './app-header.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AppHeader {
  protected readonly layout = inject(LayoutState);
  protected readonly features = inject(SessionStore).features;
}
