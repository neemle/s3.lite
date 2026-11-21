// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
import { Location } from '@angular/common';
import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { MatButton } from '@angular/material/button';
import { MatIcon } from '@angular/material/icon';
import { SOURCE_OFFER, UPSTREAM_NOTICES } from './source-offer';

/**
 * About: what this console is and where its source is. The AGPL (section 13) asks every network user of the server for an
 * offer of the corresponding source; this page is that offer. It is public: no session is needed to read it.
 */
@Component({
  selector: 'app-about-page',
  imports: [MatButton, MatIcon],
  templateUrl: './about-page.html',
  styleUrl: './about-page.scss',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AboutPage {
  private readonly location = inject(Location);

  protected readonly offer = SOURCE_OFFER;
  protected readonly notices = UPSTREAM_NOTICES;

  protected back(): void {
    this.location.back();
  }
}
