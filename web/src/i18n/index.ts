import en from './en.json';

type Dict = { [k: string]: string | Dict };

/** Look up a user-facing string by dotted key; `{name}` placeholders are filled from `vars`. */
export function t(key: string, vars: Record<string, string | number> = {}): string {
  let node: string | Dict | undefined = en as Dict;
  for (const part of key.split('.')) {
    node = typeof node === 'object' ? node[part] : undefined;
  }
  const s = typeof node === 'string' ? node : key;
  return s.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k]) : m));
}
