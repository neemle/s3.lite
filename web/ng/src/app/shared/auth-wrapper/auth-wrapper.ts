import { ChangeDetectionStrategy, Component } from '@angular/core';
import { MatIcon } from '@angular/material/icon';

/** Two-column layout of the public auth pages: promo text beside a projected form. */
@Component({
  selector: 'app-auth-wrapper',
  imports: [MatIcon],
  templateUrl: './auth-wrapper.html',
  styleUrl: './auth-wrapper.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AuthWrapper {}
