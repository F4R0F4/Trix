export function clamp(val, min, max) {
  return Math.min(Math.max(val, min), max);
}

export async function fetchLabel(id) {
  await Promise.resolve();
  return `[item:${id.trim().toUpperCase()}]`;
}
