// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) the s3.lite authors.

/** A key and its value, as the console edits them. */
export interface ConfigPair {
  readonly key: string;
  readonly value: string;
}

/** Writes the text the config API takes: `subsystem[:target] key=value key="a value with spaces"`. */
export class ConfigText {
  /** The line that sets these keys of a target; a value with a blank is put in quotes. */
  static line(target: string, pairs: readonly ConfigPair[]): string {
    return [target, ...pairs.map((pair) => `${pair.key}=${ConfigText.valueOf(pair.value)}`)].join(' ');
  }

  private static valueOf(value: string): string {
    return /\s/.test(value) ? `"${value}"` : value;
  }
}
