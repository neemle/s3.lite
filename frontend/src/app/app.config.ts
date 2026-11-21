import { ApplicationConfig, provideBrowserGlobalErrorListeners } from '@angular/core';
import { TitleStrategy } from '@angular/router';
import { provideRouter, withComponentInputBinding } from '@angular/router';

import { AppTitleStrategy } from './core/title.strategy';
import { routes } from './app.routes';

export const appConfig: ApplicationConfig = {
  providers: [provideBrowserGlobalErrorListeners(), provideRouter(routes, withComponentInputBinding()), { provide: TitleStrategy, useExisting: AppTitleStrategy }],
};
