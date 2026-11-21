// This file is part of MinIO Console Server
// Copyright (c) 2023 MinIO, Inc.
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty
// of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.
// You should have received a copy of the GNU Affero General Public License along with this program. If not, see
// <http://www.gnu.org/licenses/>.
//
// Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,
// last changed 2026-11-21.
// SPDX-License-Identifier: AGPL-3.0-or-later
/** Subset of the base64 JSON "customStyles" the server may embed in the session. */
export interface CustomStyles {
  backgroundColor?: string;
  fontColor?: string;
  borderColor?: string;
  boxBackground?: string;
  loaderColor?: string;
  linkColor?: string;
  okColor?: string;
  errorColor?: string;
  warnColor?: string;
  buttonStyles?: { backgroundColor?: string; textColor?: string };
}

/** CSS custom properties (design tokens) overridden by custom styles. */
export function customStyleTokens(
  styles: CustomStyles,
): Record<string, string | undefined> {
  return {
    '--s3l-bg': styles.backgroundColor,
    '--s3l-text': styles.fontColor,
    '--s3l-border': styles.borderColor,
    '--s3l-surface': styles.boxBackground,
    '--s3l-loader': styles.loaderColor,
    '--s3l-link': styles.linkColor,
    '--s3l-success': styles.okColor,
    '--s3l-danger': styles.errorColor,
    '--s3l-warning': styles.warnColor,
    '--s3l-primary': styles.buttonStyles?.backgroundColor,
    '--s3l-on-primary': styles.buttonStyles?.textColor,
  };
}

export function decodeCustomStyles(
  encoded: string | undefined,
): CustomStyles | null {
  if (!encoded) {
    return null;
  }
  try {
    return JSON.parse(atob(encoded)) as CustomStyles;
  } catch (error) {
    console.error('Error processing override styles, skipping.', error);
    return null;
  }
}
