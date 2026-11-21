// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.
/** Where the corresponding source of this server and console can be had (AGPL-3.0-or-later, section 13). */
export const SOURCE_OFFER = {
  licence: 'GNU Affero General Public License, version 3 or (at your option) any later version',
  licenceUrl: 'https://www.gnu.org/licenses/agpl-3.0.html',
  /** Until a public repository is named here, the operator of the server gives the source on request. */
  where:
    'The complete corresponding source code of this server and of this console is available from the operator of this server on request, and with every copy of the server that is distributed.',
} as const;

/** The works this console and server derive from. */
export const UPSTREAM_NOTICES: readonly { readonly name: string; readonly text: string }[] = [
  {
    name: 'Silo and MinIO Object Storage',
    text: 'The server is a Rust translation of Silo, a fork of MinIO Object Storage (Copyright (c) 2015-2025 MinIO, Inc.), licensed under the GNU AGPL, version 3 or later.',
  },
  {
    name: 'MinIO Console',
    text: 'The screens of this console follow MinIO Console 1.7.6 (Copyright (c) 2023 MinIO, Inc.), licensed under the GNU AGPL, version 3 or later; the Angular code was changed to talk to this server.',
  },
  {
    name: 'Third-party libraries',
    text: 'Angular and Angular Material (MIT), RxJS (Apache-2.0), Inter (SIL OFL 1.1) and Material Icons (Apache-2.0). The licence texts ship in the file 3rdpartylicenses.txt of the console.',
  },
];
