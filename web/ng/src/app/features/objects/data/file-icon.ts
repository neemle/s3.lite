/** Material icon ligature for an object key, by extension (port of the React icon map). */
const ICONS_BY_EXTENSION: ReadonlyArray<readonly [string, readonly string[]]> =
  [
    ['movie', ['mp4', 'mov', 'avi', 'mpeg', 'mpg']],
    ['music_note', ['mp3', 'm4a', 'aac']],
    ['picture_as_pdf', ['pdf']],
    ['slideshow', ['ppt', 'pptx']],
    ['table_chart', ['xls', 'xlsx']],
    ['lock', ['cer', 'crt', 'pem']],
    ['code', ['html', 'xml', 'css', 'py', 'go', 'php', 'cpp', 'h', 'java']],
    ['settings', ['cfg', 'yaml']],
    ['storage', ['sql']],
    ['font_download', ['ttf', 'otf']],
    ['description', ['doc', 'docx', 'txt', 'rtf']],
    ['folder_zip', ['zip', 'rar', 'tar', 'gz']],
    ['menu_book', ['epub', 'mobi', 'azw', 'azw3']],
    ['image', ['jpeg', 'jpg', 'gif', 'tiff', 'png', 'heic', 'dng']],
  ];

export function iconFor(key: string): string {
  if (key.endsWith('/')) {
    return 'folder';
  }
  const extension = key.toLowerCase().split('.').pop() ?? '';
  const match = ICONS_BY_EXTENSION.find(([, extensions]) =>
    extensions.includes(extension),
  );
  return match ? match[0] : 'insert_drive_file';
}
