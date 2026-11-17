// What a live daemon changes in its dashboard between two polls, as the daemon wrote it (the keys of
// `GET /dashboard`, before any schema reads them). Measured on a scratch daemon with no model loaded
// (`GET /dashboard` and `GET /status` read once a second, 30 polls in a row; the list of leaves that
// differed from one poll to the next):
//
//   30 of 30   sampled_at_ms, revision, status.hibernation.idle_ms (the daemon's clock, rebuilt at
//              every read), gpu.energy_mj (a counter), gpu.power_draw_w, host.cpu_power_w,
//              host.memory_used_mib
//   23 of 30   gpu.graphics_clock_mhz
//    6 of 30   gpu.gpu_utilization_pct, gpu.memory_utilization_pct
//    4 of 30   gpu.cached
//
// and nothing else. A model that serves moves more (the telemetry, the request counters, the
// board's memory), and each of those is a figure a screen shows. `liveTick` moves exactly these, so
// a test that feeds it to the page sees what the page sees against a real daemon: the fixtures that
// move only the clock hide a leaf that moves every second and makes a part a new object.

export type Raw = Record<string, unknown>;

function section(document: Raw, name: string): Raw | null {
  const part = document[name];
  return typeof part === 'object' && part !== null ? (part as Raw) : null;
}

function add(part: Raw, key: string, by: number): void {
  const value = part[key];
  part[key] = (typeof value === 'number' ? value : 0) + by;
}

/** `document` (not written to) `index` polls of a live, idle daemon later. */
export function liveTick(document: Raw, index: number): Raw {
  const next = structuredClone(document);
  add(next, 'sampled_at_ms', index * 1005);
  add(next, 'revision', index * 4);
  const hibernation = section(section(next, 'status') ?? {}, 'hibernation');
  if (hibernation !== null) add(hibernation, 'idle_ms', index * 1005);
  const gpu = section(next, 'gpu');
  if (gpu !== null) {
    add(gpu, 'energy_mj', index * 28_000);
    add(gpu, 'power_draw_w', (index % 3) - 1 + 0.25);
    add(gpu, 'graphics_clock_mhz', (index % 5) + 1);
    add(gpu, 'gpu_utilization_pct', index % 2);
    add(gpu, 'memory_utilization_pct', index % 2);
    gpu.cached = index % 2 === 0;
  }
  const host = section(next, 'host');
  if (host !== null) {
    add(host, 'cpu_power_w', (index % 7) + 0.5);
    add(host, 'memory_used_mib', 40 + index);
  }
  return next;
}
