// The installer explains how interrupted downloads resume when it offers a large transfer.
const LARGE_DOWNLOAD_THRESHOLD_BYTES = 362_500_000;

export function isLargeDownload(bytes: number): boolean {
  return bytes > LARGE_DOWNLOAD_THRESHOLD_BYTES;
}
