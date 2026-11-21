import { IconName } from '../shared/icon';

const IMAGE = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'bmp', 'avif', 'ico']);
const VIDEO = new Set(['mp4', 'mov', 'mkv', 'webm', 'avi', 'm4v']);
const AUDIO = new Set(['mp3', 'wav', 'flac', 'ogg', 'm4a', 'aac']);
const ARCHIVE = new Set(['zip', 'tar', 'gz', 'tgz', 'bz2', 'xz', '7z', 'rar', 'zst']);
const CODE = new Set(['js', 'ts', 'json', 'rs', 'go', 'py', 'java', 'c', 'h', 'cpp', 'css', 'html', 'xml', 'yaml', 'yml', 'toml', 'sh', 'sql']);
const TEXT = new Set(['txt', 'md', 'log', 'csv', 'tsv', 'ini', 'conf', 'cfg', 'env', ...CODE]);

/** The extension of a file name in lower case, without the dot; empty when there is none. */
export function extensionOf(name: string): string {
  const dot = name.lastIndexOf('.');
  return dot > 0 && dot < name.length - 1 ? name.slice(dot + 1).toLowerCase() : '';
}

/** The icon that tells what kind of file a name is. */
export function iconFor(name: string): IconName {
  const extension = extensionOf(name);
  if (IMAGE.has(extension)) {
    return 'image';
  }
  if (VIDEO.has(extension)) {
    return 'film';
  }
  if (AUDIO.has(extension)) {
    return 'music';
  }
  if (ARCHIVE.has(extension)) {
    return 'archive';
  }
  if (CODE.has(extension)) {
    return 'code';
  }
  return TEXT.has(extension) ? 'file-text' : 'file';
}

export function isImage(name: string): boolean {
  return IMAGE.has(extensionOf(name));
}

export function isText(name: string): boolean {
  return TEXT.has(extensionOf(name));
}
