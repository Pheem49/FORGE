//! Measures IPC from page JavaScript to Rust and back through a real native window.
//!
//! ```bash
//! forge dev --release --manifest-path examples/ipc-bench/forge.toml --runtime webview
//! ```
//! The window closes by itself and prints one `[IPC_BENCH]` JSON line. See `docs/benchmarks.md`.

use forge::{App, Channel, ForgeError, RawBytes};
use serde_json::Value;

async fn echo(payload: Value) -> Result<Value, ForgeError> {
    Ok(payload)
}

async fn echo_bytes(raw: RawBytes) -> Result<RawBytes, ForgeError> {
    Ok(raw)
}

async fn burst(chan: Channel<u32>, count: u32) -> Result<u32, ForgeError> {
    for i in 0..count {
        chan.send(i)?;
    }
    Ok(count)
}

async fn report(mut result: Value) -> Result<(), ForgeError> {
    if cfg!(debug_assertions) {
        eprintln!("[IPC_BENCH] warning: debug build; pass --release for meaningful numbers");
    }
    result["os"] = std::env::consts::OS.into();
    println!("[IPC_BENCH] {result}");
    Ok(())
}

fn app() -> App {
    App::new()
        .command("bench.echo", echo)
        .command("bench.echo_bytes", echo_bytes)
        .command("bench.burst", burst)
        .command("bench.report", report)
}

fn main() -> forge::Result<()> {
    app().run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bench_commands_round_trip() {
        let app = app()
            .configure(|cfg| cfg.permissions.allow = vec!["bench.*".into()])
            .test_harness()
            .unwrap();
        let sent = serde_json::json!({ "id": 7 });
        let got: Value = app.invoke("bench.echo", sent.clone()).await.unwrap();
        assert_eq!(got, sent);
        let bytes = app
            .invoke_raw("bench.echo_bytes", vec![1, 2, 3])
            .await
            .unwrap();
        assert_eq!(bytes, vec![1, 2, 3]);
        let (items, res) = app.invoke_stream::<_, u32, u32>("bench.burst", 10u32).await;
        assert_eq!((items.len(), res.unwrap()), (10, 10));
    }
}
