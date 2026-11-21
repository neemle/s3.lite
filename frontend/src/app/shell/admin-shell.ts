import { ChangeDetectionStrategy, Component, signal } from '@angular/core';
import { NavigationEnd, Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { inject } from '@angular/core';
import { filter } from 'rxjs';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { MessageKey, TranslatePipe } from '../core/i18n';
import { Appearance } from '../shared/appearance';
import { Icon, IconName } from '../shared/icon';
import { Brand } from './brand';
import { UserMenu } from './user-menu';

interface Entry {
  path: string;
  label: MessageKey;
  icon: IconName;
}

interface Group {
  label: MessageKey | null;
  entries: Entry[];
}

/** The pages of the administration area, in the groups an administrator thinks in. */
export const ADMIN_MENU: Group[] = [
  { label: null, entries: [{ path: 'overview', label: 'nav.overview', icon: 'home' }] },
  {
    label: 'nav.storage',
    entries: [
      { path: 'buckets', label: 'nav.buckets', icon: 'bucket' },
      { path: 'drives', label: 'nav.drives', icon: 'drive' },
      { path: 'tiers', label: 'nav.tiers', icon: 'cloud' },
    ],
  },
  {
    label: 'nav.access',
    entries: [
      { path: 'users', label: 'nav.users', icon: 'user' },
      { path: 'groups', label: 'nav.groups', icon: 'users' },
      { path: 'policies', label: 'nav.policies', icon: 'shield' },
      { path: 'keys', label: 'nav.keys', icon: 'key' },
    ],
  },
  {
    label: null,
    entries: [
      { path: 'settings', label: 'nav.settings', icon: 'sliders' },
      { path: 'health', label: 'nav.health', icon: 'pulse' },
    ],
  },
];

/** The frame of the administration area: the menu on the left and the page next to it. */
@Component({
  selector: 'app-admin-shell',
  imports: [Appearance, Brand, Icon, RouterLink, RouterLinkActive, RouterOutlet, TranslatePipe, UserMenu],
  changeDetection: ChangeDetectionStrategy.OnPush,
  styles: `
    :host { display: grid; grid-template-columns: var(--nav-w) minmax(0, 1fr); min-height: 100dvh; }
    aside { position: sticky; top: 0; align-self: start; height: 100dvh; display: flex; flex-direction: column; gap: var(--s4); padding: var(--s4) var(--s3); background: var(--surface); border-right: 1px solid var(--line); overflow-y: auto; }
    aside .head { display: grid; gap: var(--s1); padding: var(--s1) var(--s2) var(--s2); }
    aside .head small { color: var(--text-3); font-weight: 600; letter-spacing: 0.04em; text-transform: uppercase; font-size: var(--fs-xs); }
    .group { display: grid; gap: 2px; }
    .group h3 { padding: var(--s2) var(--s3) var(--s1); color: var(--text-3); font-size: var(--fs-xs); font-weight: 600; letter-spacing: 0.04em; text-transform: uppercase; }
    .link { display: flex; align-items: center; gap: var(--s3); padding: var(--s2) var(--s3); border-radius: var(--r-sm); color: var(--text-2); font-weight: 500; }
    .link:hover { background: var(--surface-2); color: var(--text); text-decoration: none; }
    .link.active { background: var(--accent-soft); color: var(--accent); }
    .back { margin-top: auto; }
    .content { display: grid; grid-template-rows: auto 1fr; grid-template-columns: minmax(0, 1fr); min-width: 0; }
    header { position: sticky; top: 0; z-index: 20; display: flex; align-items: center; gap: var(--s3); height: var(--bar-h); padding: 0 var(--s5); background: color-mix(in srgb, var(--bg) 88%, transparent); backdrop-filter: blur(8px); border-bottom: 1px solid var(--line); }
    header .menu-button { display: none; }
    .scrim { display: none; }
    .skip { position: absolute; left: var(--s3); top: -3rem; z-index: 50; padding: var(--s2) var(--s3); background: var(--surface); border-radius: var(--r-sm); }
    .skip:focus { top: var(--s2); }
    @media (max-width: 900px) {
      :host { grid-template-columns: minmax(0, 1fr); }
      aside { position: fixed; z-index: 60; inset: 0 auto 0 0; width: min(18rem, 85vw); translate: -100% 0; transition: translate var(--t) var(--ease); box-shadow: var(--shadow); }
      aside.open { translate: 0 0; }
      .scrim.open { display: block; position: fixed; inset: 0; z-index: 55; background: var(--overlay); }
      header { padding: 0 var(--s3); }
      header .menu-button { display: inline-flex; }
    }
  `,
  template: `
    <a class="skip" href="#main">{{ 'skip.content' | t }}</a>
    <aside [class.open]="menuOpen()" [attr.aria-label]="'admin.title' | t">
      <div class="head"><app-brand /><small>{{ 'admin.title' | t }}</small></div>
      @for (group of menu; track $index) {
        <div class="group">
          @if (group.label) {
            <h3>{{ group.label | t }}</h3>
          }
          @for (entry of group.entries; track entry.path) {
            <a class="link" [routerLink]="entry.path" routerLinkActive="active"><app-icon [name]="entry.icon" [size]="18" />{{ entry.label | t }}</a>
          }
        </div>
      }
      <a class="link back" routerLink="/files"><app-icon name="chevron-left" [size]="18" />{{ 'admin.backToFiles' | t }}</a>
    </aside>
    <div class="scrim" [class.open]="menuOpen()" (click)="menuOpen.set(false)"></div>
    <div class="content">
      <header>
        <button type="button" class="btn ghost icon menu-button" [attr.aria-label]="'menu.open' | t" (click)="menuOpen.set(true)"><app-icon name="menu" [size]="20" /></button>
        <div class="grow"></div>
        <app-appearance />
        <app-user-menu area="admin" />
      </header>
      <main id="main"><router-outlet /></main>
    </div>
  `,
})
export class AdminShell {
  protected readonly menu = ADMIN_MENU;
  protected readonly menuOpen = signal(false);

  constructor() {
    // A page that was chosen in the drawer of a phone closes it.
    inject(Router)
      .events.pipe(filter((event) => event instanceof NavigationEnd), takeUntilDestroyed())
      .subscribe(() => this.menuOpen.set(false));
  }
}
