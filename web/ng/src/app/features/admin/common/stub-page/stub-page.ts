import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { ActivatedRoute } from '@angular/router';
import { MatIcon } from '@angular/material/icon';
import { PageHeader } from '../../../../shared/page-header/page-header';

/** Route data read by the stub page. */
export interface StubRouteData {
  readonly title: string;
  readonly message: string;
  readonly icon: string;
}

/**
 * Placeholder for admin screens whose server API is missing from swagger.yml (tiers, site
 * replication, support diagnostics, KMS key import) or deliberately dropped (subscription).
 */
@Component({
  selector: 'app-admin-stub-page',
  imports: [MatIcon, PageHeader],
  templateUrl: './stub-page.html',
  styleUrl: './stub-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AdminStubPage {
  protected readonly data = inject(ActivatedRoute).snapshot
    .data as StubRouteData;
}
