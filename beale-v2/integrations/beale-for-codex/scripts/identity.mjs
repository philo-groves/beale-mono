import { createHash } from 'node:crypto';

// Preserve the source release version; only the packaged build metadata changes.
export function buildVersion(baseVersion, files) {
  if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(baseVersion)) {
    throw new Error('Plugin source version must be a base semantic version without build metadata.');
  }
  const hash = createHash('sha256');
  const ordered = [...files].sort(([left],[right]) => left < right ? -1 : left > right ? 1 : 0);
  for (const [path, contents] of ordered) {
    const bytes = Buffer.from(contents);
    hash.update(path).update('\0').update(String(bytes.length)).update('\0').update(bytes);
  }
  return `${baseVersion}+build.${hash.digest('hex').slice(0,16)}`;
}
