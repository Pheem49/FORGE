// WebKit rounds performance.now() to 1 ms, so single calls cannot be timed. Latency is therefore
// measured over batches of sequential calls, and percentiles are taken over batch averages.
const ROUNDS = 5;
const BATCHES = 100;
const BATCH_SIZE = 20;
const CONCURRENT_CALLS = 2000;
const IN_FLIGHT = 50;
const BINARY_ITERS = 50;
const MIB = 1024 * 1024;
const STREAM_CHUNKS = 10000;

const { forge } = window;
const log = document.getElementById("log");
const message = (id) => ({ id, text: "hello forge benchmark" });
const sorted = (xs) => [...xs].sort((a, b) => a - b);
const percentile = (xs, p) => sorted(xs)[Math.min(xs.length - 1, Math.floor(xs.length * p))];
const median = (xs) => percentile(xs, 0.5);

async function sequential(batches) {
  const perCall = [];
  for (let b = 0; b < batches; b++) {
    const start = performance.now();
    for (let i = 0; i < BATCH_SIZE; i++) {
      const res = await forge.invoke("bench.echo", message(i));
      if (res.id !== i) throw new Error("echo mismatch");
    }
    perCall.push((performance.now() - start) / BATCH_SIZE);
  }
  return perCall;
}

async function concurrent() {
  let next = 0;
  const worker = async () => {
    while (next < CONCURRENT_CALLS) await forge.invoke("bench.echo", message(next++));
  };
  const start = performance.now();
  await Promise.all(Array.from({ length: IN_FLIGHT }, worker));
  return CONCURRENT_CALLS / ((performance.now() - start) / 1000);
}

async function binary() {
  const payload = new Uint8Array(MIB).fill(0xab);
  const start = performance.now();
  for (let i = 0; i < BINARY_ITERS; i++) {
    const out = await forge.invoke("bench.echo_bytes", payload);
    if (out.length !== MIB || out[MIB - 1] !== 0xab) throw new Error("binary mismatch");
  }
  return (performance.now() - start) / BINARY_ITERS;
}

async function stream() {
  let received = 0;
  let last = 0;
  const start = performance.now();
  const handle = forge.stream("bench.burst", STREAM_CHUNKS, () => {
    received++;
    last = performance.now();
  });
  await handle.result;
  if (received !== STREAM_CHUNKS) throw new Error(`stream lost chunks: ${received}`);
  return STREAM_CHUNKS / ((last - start) / 1000);
}

async function main() {
  await sequential(10); // warm-up
  await binary();
  const latency = [];
  const ops = [];
  const binaryMs = [];
  const chunks = [];
  for (let r = 1; r <= ROUNDS; r++) {
    log.textContent = `Round ${r} of ${ROUNDS}`;
    latency.push(...(await sequential(BATCHES)));
    ops.push(await concurrent());
    binaryMs.push(await binary());
    chunks.push(await stream());
  }
  const round = (x, digits) => Number(x.toFixed(digits));
  return {
    runtime: forge.runtime,
    json_ms_p50: round(median(latency), 3),
    json_ms_p95: round(percentile(latency, 0.95), 3),
    json_concurrent_ops_per_sec: Math.round(median(ops)),
    binary_1mib_round_trip_ms: round(median(binaryMs), 2),
    binary_mib_per_sec: Math.round(2000 / median(binaryMs)),
    stream_chunks_per_sec: Math.round(median(chunks)),
    user_agent: navigator.userAgent,
  };
}

main()
  .catch((err) => ({ error: String(err) }))
  .then((result) => {
    log.textContent = JSON.stringify(result, null, 2);
    return forge.invoke("bench.report", result);
  })
  .finally(() => forge.window.destroy());
