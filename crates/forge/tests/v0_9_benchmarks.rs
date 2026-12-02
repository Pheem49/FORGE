//! Zero-dependency reproducible micro-benchmark suite for FORGE core subsystems.
//!
//! Run in release mode:
//! ```bash
//! cargo test --release -p forge-app --test v0_9_benchmarks -- --ignored --nocapture
//! ```

use std::time::Instant;

use forge::{App, Channel, ForgeError, RawBytes};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct EchoReq {
    id: u64,
    text: String,
}

#[derive(Serialize, Deserialize)]
struct EchoRes {
    id: u64,
    len: usize,
}

async fn cmd_echo(req: EchoReq) -> Result<EchoRes, ForgeError> {
    Ok(EchoRes {
        id: req.id,
        len: req.text.len(),
    })
}

async fn cmd_echo_bytes(raw: RawBytes) -> Result<RawBytes, ForgeError> {
    Ok(raw)
}

async fn cmd_stream_burst(chan: Channel<u32>, count: u32) -> Result<u32, ForgeError> {
    for i in 0..count {
        chan.send(i)?;
    }
    Ok(count)
}

#[test]
#[ignore = "run explicitly with --release -- --ignored --nocapture"]
fn bench_headless_boot() {
    let iters = 100u32;
    let start = Instant::now();
    for _ in 0..iters {
        let app = App::new()
            .configure(|cfg| {
                cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
                cfg.permissions.allow = vec!["echo".into()];
            })
            .command("echo", cmd_echo)
            .headless()
            .unwrap();
        app.shutdown();
    }
    let elapsed = start.elapsed();
    let avg_us = elapsed.as_secs_f64() * 1_000_000.0 / f64::from(iters);
    println!(
        "[BENCH] headless_boot: {iters} iters in {:.2}ms (avg {:.1} µs / boot)",
        elapsed.as_secs_f64() * 1000.0,
        avg_us
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run explicitly with --release -- --ignored --nocapture"]
async fn bench_json_ipc_latency() {
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["echo".into()];
        })
        .command("echo", cmd_echo)
        .headless()
        .unwrap();

    // Warmup
    for i in 0..100u64 {
        let _: EchoRes = app
            .invoke(
                "echo",
                serde_json::json!({ "id": i, "text": "hello forge benchmark" }),
            )
            .await
            .unwrap();
    }

    let iters = 2_000usize;
    let mut samples_us = Vec::with_capacity(iters);
    let total_start = Instant::now();
    for i in 0..iters {
        let t0 = Instant::now();
        let _: EchoRes = app
            .invoke(
                "echo",
                serde_json::json!({ "id": i as u64, "text": "hello forge benchmark" }),
            )
            .await
            .unwrap();
        samples_us.push(t0.elapsed().as_secs_f64() * 1_000_000.0);
    }
    let total = total_start.elapsed();
    samples_us.sort_by(|a, b| a.total_cmp(b));
    let p50 = samples_us[iters / 2];
    let p95 = samples_us[(iters * 95) / 100];
    let p99 = samples_us[(iters * 99) / 100];
    let ops = iters as f64 / total.as_secs_f64();

    println!(
        "[BENCH] json_ipc_latency: {iters} calls in {:.2}ms ({:.0} ops/sec) | p50={p50:.1}µs p95={p95:.1}µs p99={p99:.1}µs",
        total.as_secs_f64() * 1000.0,
        ops
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run explicitly with --release -- --ignored --nocapture"]
async fn bench_binary_ipc_throughput() {
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["bin".into()];
        })
        .command("bin", cmd_echo_bytes)
        .headless()
        .unwrap();

    let payload = vec![0xABu8; 1024 * 1024]; // 1 MiB
    let iters = 100usize;
    let start = Instant::now();
    for _ in 0..iters {
        let out = app.invoke_raw("bin", payload.clone()).await.unwrap();
        assert_eq!(out.len(), payload.len());
    }
    let elapsed = start.elapsed();
    let total_mib = (iters * 2) as f64; // 1 MiB in + 1 MiB out per round-trip
    println!(
        "[BENCH] binary_ipc_1mib_roundtrip: {iters} x 1 MiB in {:.2}ms ({:.1} MiB/s bidirectional)",
        elapsed.as_secs_f64() * 1000.0,
        total_mib / elapsed.as_secs_f64()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run explicitly with --release -- --ignored --nocapture"]
async fn bench_streaming_ipc_throughput() {
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["stream".into()];
        })
        .command("stream", cmd_stream_burst)
        .headless()
        .unwrap();

    let count = 1_000u32;
    let start = Instant::now();
    let (items, res) = app.invoke_stream::<_, u32, u32>("stream", count).await;
    let elapsed = start.elapsed();
    assert_eq!(res.unwrap(), count);
    assert_eq!(items.len(), count as usize);
    println!(
        "[BENCH] streaming_ipc: {count} chunks in {:.2}ms ({:.0} chunks/sec)",
        elapsed.as_secs_f64() * 1000.0,
        f64::from(count) / elapsed.as_secs_f64()
    );
}
