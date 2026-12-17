import type { FolderNode } from './api-types';

/** Parent folder path ('' for top-level folders, null for the root itself). */
export function parentPath(path: string): string | null {
  if (path === '') return null;
  const i = path.lastIndexOf('/');
  return i < 0 ? '' : path.slice(0, i);
}

/** Children per folder path, keeping the server's order (siblings by name). */
export function childrenByParent(nodes: readonly FolderNode[]): Map<string, FolderNode[]> {
  const map = new Map<string, FolderNode[]>();
  for (const node of nodes) {
    const parent = parentPath(node.path);
    if (parent === null) continue;
    const list = map.get(parent);
    if (list) list.push(node);
    else map.set(parent, [node]);
  }
  return map;
}

/** Breadcrumb segments of a folder path: [{ name, path }]. */
export function crumbs(path: string): { name: string; path: string }[] {
  if (path === '') return [];
  const parts = path.split('/');
  return parts.map((name, i) => ({ name, path: parts.slice(0, i + 1).join('/') }));
}

/** Folder paths that must be expanded so that `path` is visible. */
export function ancestors(path: string): string[] {
  const out = [''];
  for (const crumb of crumbs(path).slice(0, -1)) out.push(crumb.path);
  return out;
}
