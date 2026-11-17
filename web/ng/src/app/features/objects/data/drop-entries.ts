import { UploadItem } from './transfer-store';

/** Items from `<input type=file>`; folder picks carry `webkitRelativePath`. */
export function itemsFromFileList(files: FileList | null): UploadItem[] {
  return Array.from(files ?? []).map((file) => ({
    file,
    relativePath: file.webkitRelativePath,
  }));
}

function fileOf(entry: FileSystemFileEntry): Promise<File> {
  return new Promise((resolve, reject) => entry.file(resolve, reject));
}

function readBatch(
  reader: FileSystemDirectoryReader,
): Promise<FileSystemEntry[]> {
  return new Promise((resolve, reject) => reader.readEntries(resolve, reject));
}

/** `readEntries` returns chunks; keep reading until it is empty. */
async function childrenOf(
  directory: FileSystemDirectoryEntry,
): Promise<FileSystemEntry[]> {
  const reader = directory.createReader();
  const all: FileSystemEntry[] = [];
  for (
    let batch = await readBatch(reader);
    batch.length > 0;
    batch = await readBatch(reader)
  ) {
    all.push(...batch);
  }
  return all;
}

async function walk(entry: FileSystemEntry): Promise<UploadItem[]> {
  if (entry.isFile) {
    const file = await fileOf(entry as FileSystemFileEntry);
    return [{ file, relativePath: entry.fullPath.replace(/^\/+/, '') }];
  }
  const children = await childrenOf(entry as FileSystemDirectoryEntry);
  return (await Promise.all(children.map(walk))).flat();
}

/** Entries must be read synchronously from the drop event, the traversal is async. */
export function entriesFromDrop(transfer: DataTransfer): FileSystemEntry[] {
  return Array.from(transfer.items)
    .filter((item) => item.kind === 'file')
    .map((item) => item.webkitGetAsEntry())
    .filter((entry): entry is FileSystemEntry => entry !== null);
}

export async function itemsFromEntries(
  entries: readonly FileSystemEntry[],
): Promise<UploadItem[]> {
  return (await Promise.all(entries.map(walk))).flat();
}
