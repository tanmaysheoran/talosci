import type { TraceDiffPoint } from "../../types";

export function sampleTrace(
  trace: readonly TraceDiffPoint[],
  time: number,
  side: "base" | "head",
): TraceDiffPoint | undefined {
  const key = side === "base" ? "base_time_s" : "head_time_s";
  let low = 0;
  let high = trace.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    if (trace[middle][key] <= time) low = middle + 1;
    else high = middle;
  }
  const left = trace[low - 1];
  const right = trace[low];
  if (!left || !right) return left ?? right;
  const fraction = (time - left[key]) / (right[key] - left[key]);
  const result = { ...left };
  for (const field of Object.keys(left) as Array<keyof TraceDiffPoint>) {
    result[field] = left[field] + fraction * (right[field] - left[field]);
  }
  return result;
}

export function advanceClock(elapsed: number, deltaMs: number, speed: number, duration: number) {
  return Math.min(duration, Math.max(0, elapsed + deltaMs * speed / 1000));
}
