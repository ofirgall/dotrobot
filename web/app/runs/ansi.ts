// eslint-disable-next-line no-control-regex
const ANSI = /\u001b\[[0-9;?]*[ -/]*[@-~]|\u001b\][^\u0007\u001b]*(?:\u0007|\u001b\\)|\u001b[@-Z\\-_]/g;

/** Remove terminal escape sequences (`--color never` should make this a no-op). */
export const stripAnsi = (s: string): string => (s.includes("\u001b") ? s.replace(ANSI, "") : s);
