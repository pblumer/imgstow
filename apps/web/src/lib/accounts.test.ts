import { describe, expect, it } from 'vitest';
import { passwordProblem } from './accounts';

describe('passwordProblem', () => {
  it('asks for ten characters and the same repetition', () => {
    expect(passwordProblem('short', 'short')).toBe('account.tooShort');
    expect(passwordProblem('long enough!', 'long enough?')).toBe('account.mismatch');
    expect(passwordProblem('long enough!', 'long enough!')).toBeNull();
    // Characters, not bytes or UTF-16 units.
    expect(passwordProblem('🌄🌄🌄🌄🌄🌄🌄🌄🌄', '🌄🌄🌄🌄🌄🌄🌄🌄🌄')).toBe('account.tooShort');
  });
});
