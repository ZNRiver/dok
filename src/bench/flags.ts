// Modified for Dok from Terax by Crynta. See NOTICE.
/**
 * Experiment toggles for the app lab. They are plain `localStorage` entries named
 * `dok:bench:<name>` that scripts/app-lab/run.py sets through the scenario, and they only
 * exist in builds made with DOK_BENCH=1: callers guard with `__DOK_BENCH__`, which is a
 * literal `false` in a normal build, so neither the lookup nor the branch it guards is shipped.
 */
export const BENCH_FLAG_PREFIX = "dok:bench:";

export function benchFlag(name: string): string | null {
  if (!__DOK_BENCH__) return null;
  try {
    return window.localStorage.getItem(BENCH_FLAG_PREFIX + name);
  } catch {
    return null;
  }
}

export function benchFlagOn(name: string): boolean {
  const value = benchFlag(name);
  return value !== null && value !== "" && value !== "0" && value !== "off";
}
