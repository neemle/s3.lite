/** Hands a blob (or a direct URL) to the browser as a file download. */
export function saveBlob(blob: Blob, filename: string): void {
  const href = URL.createObjectURL(blob);
  clickDownloadLink(href, filename);
  setTimeout(() => URL.revokeObjectURL(href), 10_000);
}

export function clickDownloadLink(href: string, filename: string): void {
  const link = document.createElement('a');
  link.href = href;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
}

/** Saves text as a file through a temporary object URL (nothing leaves the browser). */
export function saveTextFile(
  fileName: string,
  text: string,
  type = 'application/json',
): void {
  saveBlob(new Blob([text], { type }), fileName);
}
