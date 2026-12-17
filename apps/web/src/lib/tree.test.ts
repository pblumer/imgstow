import { describe, expect, it } from 'vitest';
import type { FolderNode } from './api-types';
import { ancestors, childrenByParent, crumbs, parentPath } from './tree';

const node = (path: string): FolderNode => ({
  path,
  name: path.split('/').pop() || 'root',
  depth: path ? path.split('/').length : 0,
  media_count: 1,
  total_count: 1,
});

describe('tree', () => {
  it('finds parents', () => {
    expect(parentPath('')).toBeNull();
    expect(parentPath('Noel')).toBe('');
    expect(parentPath('Noel/2024')).toBe('Noel');
  });

  it('groups children in server order', () => {
    const map = childrenByParent(['', 'A', 'A/x', 'B'].map(node));
    expect(map.get('')!.map((n) => n.path)).toEqual(['A', 'B']);
    expect(map.get('A')!.map((n) => n.path)).toEqual(['A/x']);
    expect(map.has('B')).toBe(false);
  });

  it('builds breadcrumbs and ancestors', () => {
    expect(crumbs('Noel/2024')).toEqual([
      { name: 'Noel', path: 'Noel' },
      { name: '2024', path: 'Noel/2024' },
    ]);
    expect(crumbs('')).toEqual([]);
    expect(ancestors('Noel/2024/x')).toEqual(['', 'Noel', 'Noel/2024']);
  });
});
