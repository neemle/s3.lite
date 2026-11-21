// Puts the licence header on every source file of the console that has none (idempotent).
//
// The screens of this console are a port of MinIO Console 1.7.6 (AGPL-3.0-or-later): a file ported from it carries the two original
// lines, the AGPL notice and the modification line of AGPL section 5(a). Files written for s3.lite (src/app/adapter) carry an SPDX
// line and are left alone here.
//
//   node scripts/add-license-headers.mjs
import { readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const NOTICE = [
  'This file is part of MinIO Console Server',
  'Copyright (c) 2023 MinIO, Inc.',
  '',
  'This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public',
  'License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.',
  'This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty',
  'of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.',
  'You should have received a copy of the GNU Affero General Public License along with this program. If not, see',
  '<http://www.gnu.org/licenses/>.',
  '',
  'Modified (AGPL-3.0 section 5(a)): ported from React to Angular and adapted to the s3.lite server by the s3.lite authors,',
  'last changed 2026-11-21.',
  'SPDX-License-Identifier: AGPL-3.0-or-later',
];

const COMMENTS = {
  '.ts': (lines) => lines.map((line) => (line ? `// ${line}` : '//')).join('\n') + '\n',
  '.scss': (lines) => lines.map((line) => (line ? `// ${line}` : '//')).join('\n') + '\n',
  '.html': (lines) => `<!--\n${lines.join('\n')}\n-->\n`,
};

const SKIPPED_DIRECTORIES = new Set(['adapter', 'node_modules', 'dist']);
const ALREADY_THERE = /This file is part of MinIO Console Server|SPDX-License-Identifier/;

function* files(directory) {
  for (const name of readdirSync(directory)) {
    const path = join(directory, name);
    if (statSync(path).isDirectory()) {
      if (!SKIPPED_DIRECTORIES.has(name)) {
        yield* files(path);
      }
    } else {
      yield path;
    }
  }
}

let changed = 0;
for (const path of files('src')) {
  const extension = path.slice(path.lastIndexOf('.'));
  const header = COMMENTS[extension];
  if (!header || path.endsWith('.spec.ts')) {
    continue;
  }
  const text = readFileSync(path, 'utf8');
  if (ALREADY_THERE.test(text.slice(0, 2000))) {
    continue;
  }
  writeFileSync(path, header(NOTICE) + text);
  changed += 1;
}
console.log(`headers added to ${changed} files`);
