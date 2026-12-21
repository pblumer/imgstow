// What a role in a library allows (ADR 0055); mirrors the server's table.
// The server decides; the web only hides what would be refused.
import type { LibraryRole } from './api-types';

export type Permission =
  | 'view'
  | 'download'
  | 'import'
  | 'create'
  | 'change'
  | 'delete'
  | 'share'
  | 'purge'
  | 'storage'
  | 'manage';

const VIEWER: readonly Permission[] = ['view', 'download'];
const EDITOR: readonly Permission[] = [...VIEWER, 'import', 'create', 'change', 'delete'];
const ADMIN: readonly Permission[] = [...EDITOR, 'share', 'purge', 'storage', 'manage'];

export const ROLES: readonly LibraryRole[] = ['viewer', 'editor', 'admin'];

/** Whether `role` allows `permission`. Without a role (the desktop app, an
 * access key) everything is allowed. */
export function allows(role: LibraryRole | null | undefined, permission: Permission): boolean {
  if (!role) return true;
  const granted = role === 'viewer' ? VIEWER : role === 'editor' ? EDITOR : ADMIN;
  return granted.includes(permission);
}
