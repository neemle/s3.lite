import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  inject,
} from '@angular/core';
import { Authenticator } from '../../core/auth/authenticator';
import { LoadingState } from '../../shared/loading-state/loading-state';

/** /logout: ends the session, then reloads the app at /login so no state survives. */
@Component({
  selector: 'app-logout-page',
  imports: [LoadingState],
  template: '<app-loading-state />',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LogoutPage implements OnInit {
  private readonly authenticator = inject(Authenticator);

  async ngOnInit(): Promise<void> {
    await this.authenticator.logout();
    window.location.assign(new URL('login', document.baseURI).href);
  }
}
