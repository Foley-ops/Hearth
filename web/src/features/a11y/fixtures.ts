/** Test fixtures for accessibility (S355): `a11y.get` answers. */
import type { A11yInfo, A11yPrefs } from './A11yProvider';

export const LANGUAGES = [
  { code: 'es', name: 'Español', rtl: false },
  { code: 'vi', name: 'Tiếng Việt', rtl: false },
  { code: 'ar', name: 'العربية', rtl: true },
];

/** An adult's `a11y.get`. */
export function adultInfo(prefs: Partial<A11yPrefs> = {}, extra: Partial<A11yInfo> = {}): A11yInfo {
  return {
    prefs: { display: 'standard', showReadAloud: false, voiceTyping: false, translateTo: null, ...prefs },
    voice: 'device',
    languages: LANGUAGES,
    translate: { available: true },
    voiceTyping: { featureOn: true, speechReady: true, available: true, on: !!prefs.voiceTyping },
    ...extra,
  };
}

/** A student's `a11y.get`: prefs and voice only. */
export function studentInfo(prefs: Partial<A11yPrefs> = {}): A11yInfo {
  return {
    prefs: { display: 'standard', showReadAloud: false, voiceTyping: false, translateTo: null, ...prefs },
    voice: 'device',
  };
}

/** `a11y.set` that merges the patch into `info`'s prefs (as the server does). */
export function setter(info: A11yInfo) {
  return (patch: Partial<A11yPrefs>) => {
    info.prefs = { ...info.prefs, ...patch };
    return { prefs: info.prefs };
  };
}
