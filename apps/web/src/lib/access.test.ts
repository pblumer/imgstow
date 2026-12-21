import { describe, expect, it } from 'vitest';
import { allows } from './access';

describe('allows', () => {
  it('lets viewers look and download only', () => {
    expect(allows('viewer', 'view')).toBe(true);
    expect(allows('viewer', 'download')).toBe(true);
    expect(allows('viewer', 'change')).toBe(false);
    expect(allows('viewer', 'import')).toBe(false);
  });
  it('lets editors change but not purge or manage', () => {
    expect(allows('editor', 'change')).toBe(true);
    expect(allows('editor', 'delete')).toBe(true);
    expect(allows('editor', 'purge')).toBe(false);
    expect(allows('editor', 'storage')).toBe(false);
    expect(allows('editor', 'manage')).toBe(false);
  });
  it('lets administrators do everything', () => {
    expect(allows('admin', 'manage')).toBe(true);
    expect(allows('admin', 'storage')).toBe(true);
  });
  it('allows everything without a role', () => {
    expect(allows(undefined, 'manage')).toBe(true);
    expect(allows(null, 'purge')).toBe(true);
  });
});
