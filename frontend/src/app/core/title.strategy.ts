import { Injectable, effect, inject, signal } from '@angular/core';
import { Title } from '@angular/platform-browser';
import { RouterStateSnapshot, TitleStrategy } from '@angular/router';
import { I18n } from './i18n';

const SUFFIX = 's3.lite';

/** The title of the browser tab: the title of the page in the language of the user, then the name of the product. */
@Injectable({ providedIn: 'root' })
export class AppTitleStrategy extends TitleStrategy {
  private readonly title = inject(Title);
  private readonly i18n = inject(I18n);
  /** The key of the title of the page on show; the routes carry keys of the dictionaries, not texts. */
  private readonly key = signal<string | undefined>(undefined);

  constructor() {
    super();
    // A change of the language changes the title of the page that is on show.
    effect(() => this.show(this.key()));
  }

  override updateTitle(snapshot: RouterStateSnapshot): void {
    this.key.set(this.buildTitle(snapshot));
  }

  private show(key: string | undefined): void {
    const text = key ? this.i18n.maybe(key) : null;
    this.title.setTitle(text ? `${text} · ${SUFFIX}` : SUFFIX);
  }
}
