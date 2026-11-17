import { ChangeDetectionStrategy, Component, input } from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { MatMenu, MatMenuItem, MatMenuTrigger } from '@angular/material/menu';
import { RedirectRule } from '../../../api/models/redirect-rule';

export function ruleLabel(rule: RedirectRule): string {
  return rule.serviceType
    ? `${rule.displayName} - ${rule.serviceType}`
    : (rule.displayName ?? '');
}

/** Single sign-on entry: one button for one identity provider, a menu for several. */
@Component({
  selector: 'app-sso-selector',
  imports: [MatButton, MatIcon, MatMenu, MatMenuItem, MatMenuTrigger],
  templateUrl: './sso-selector.html',
  styleUrl: './sso-selector.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class SsoSelector {
  readonly rules = input.required<readonly RedirectRule[]>();
  protected readonly label = ruleLabel;

  protected go(rule: RedirectRule): void {
    if (rule.redirect) {
      window.location.href = rule.redirect;
    }
  }
}
