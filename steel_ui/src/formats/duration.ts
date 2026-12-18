/** Seconds as `m:ss`, the way a result is written on a results board. */
export function asDuration(seconds: number | null | undefined): string {
  if (seconds == null) return "—";
  // **The sign comes off first.** A negative leg is a real thing — two control stations
  // whose clocks disagree — and dividing it straight through gives `-1:-19`, because
  // JavaScript's `%` keeps the sign of the numerator. The magnitude is formatted and the
  // minus put back in front, which is how a stopwatch would write it.
  const negative = seconds < 0;
  const whole = Math.abs(seconds);
  const m = Math.floor(whole / 60);
  const s = whole % 60;
  return `${negative ? "-" : ""}${m}:${String(s).padStart(2, "0")}`;
}
