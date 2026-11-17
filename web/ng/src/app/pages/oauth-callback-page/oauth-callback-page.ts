import {
  ChangeDetectionStrategy,
  Component,
  OnInit,
  inject,
  signal,
} from '@angular/core';
import { MatAnchor } from '@angular/material/button';
import { ActivatedRoute, Router, RouterLink } from '@angular/router';
import { Authenticator } from '../../core/auth/authenticator';
import { RedirectPath } from '../../core/auth/redirect-path';
import { ApiFailure, toApiFailure } from '../../core/http/api-failure';
import { AuthWrapper } from '../../shared/auth-wrapper/auth-wrapper';
import { ErrorBanner } from '../../shared/error-banner/error-banner';
import { LoadingState } from '../../shared/loading-state/loading-state';

/** OIDC return leg: exchanges ?code&state for a session, or shows the IdP error. */
@Component({
  selector: 'app-oauth-callback-page',
  imports: [AuthWrapper, ErrorBanner, LoadingState, MatAnchor, RouterLink],
  templateUrl: './oauth-callback-page.html',
  styleUrl: './oauth-callback-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class OauthCallbackPage implements OnInit {
  private readonly query = inject(ActivatedRoute).snapshot.queryParamMap;
  private readonly authenticator = inject(Authenticator);
  private readonly router = inject(Router);
  private readonly redirect = inject(RedirectPath);

  protected readonly failure = signal<ApiFailure | null>(null);

  ngOnInit(): void {
    const error = this.query.get('error');
    const description = this.query.get('errorDescription');
    if (error || description) {
      this.failure.set(new ApiFailure(0, error ?? '', description ?? ''));
    } else {
      void this.complete(
        this.query.get('code') ?? '',
        this.query.get('state') ?? '',
      );
    }
  }

  private async complete(code: string, state: string): Promise<void> {
    try {
      await this.authenticator.completeOauth(code, state);
      await this.router.navigateByUrl(this.redirect.consume('/'));
    } catch (error) {
      this.failure.set(toApiFailure(error));
    }
  }
}
