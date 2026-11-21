import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { I18n, LANGUAGES, LangPreference, TranslatePipe } from '../core/i18n';
import { ThemeMode, ThemeService } from '../core/theme.service';
import { Dropdown } from './dropdown';
import { Icon } from './icon';

/** The two choices every screen offers: the language and the theme (light, dark or the system's). */
@Component({
  selector: 'app-appearance',
  imports: [Dropdown, Icon, TranslatePipe],
  changeDetection: ChangeDetectionStrategy.OnPush,
  template: `
    <app-dropdown [label]="'lang.label' | t" [iconOnly]="true">
      <ng-container trigger><app-icon name="globe" [size]="18" /></ng-container>
      <div class="group">{{ 'lang.label' | t }}</div>
      <button type="button" role="menuitemradio" [attr.aria-checked]="i18n.preference() === 'auto'" (click)="pick('auto')">
        <app-icon name="check" [size]="16" [style.opacity]="i18n.preference() === 'auto' ? 1 : 0" />{{ 'lang.auto' | t }}
      </button>
      @for (entry of languages; track entry.code) {
        <button type="button" role="menuitemradio" [attr.aria-checked]="i18n.preference() === entry.code" (click)="pick(entry.code)">
          <app-icon name="check" [size]="16" [style.opacity]="i18n.preference() === entry.code ? 1 : 0" />{{ entry.name }}
        </button>
      }
    </app-dropdown>
    <app-dropdown [label]="'theme.label' | t" [iconOnly]="true">
      <ng-container trigger><app-icon [name]="icon()" [size]="18" /></ng-container>
      <div class="group">{{ 'theme.label' | t }}</div>
      @for (mode of modes; track mode.value) {
        <button type="button" role="menuitemradio" [attr.aria-checked]="theme.mode() === mode.value" (click)="theme.set(mode.value)">
          <app-icon name="check" [size]="16" [style.opacity]="theme.mode() === mode.value ? 1 : 0" /><app-icon [name]="mode.icon" [size]="16" />{{ mode.label | t }}
        </button>
      }
    </app-dropdown>
  `,
  styles: ':host { display: inline-flex; gap: 0.25rem; }',
})
export class Appearance {
  protected readonly i18n = inject(I18n);
  protected readonly theme = inject(ThemeService);
  protected readonly languages = LANGUAGES;
  protected readonly modes = [
    { value: 'auto' as ThemeMode, icon: 'monitor' as const, label: 'theme.auto' as const },
    { value: 'light' as ThemeMode, icon: 'sun' as const, label: 'theme.light' as const },
    { value: 'dark' as ThemeMode, icon: 'moon' as const, label: 'theme.dark' as const },
  ];

  protected icon(): 'monitor' | 'sun' | 'moon' {
    return this.modes.find((mode) => mode.value === this.theme.mode())?.icon ?? 'monitor';
  }

  protected pick(preference: LangPreference): void {
    this.i18n.prefer(preference);
  }
}
