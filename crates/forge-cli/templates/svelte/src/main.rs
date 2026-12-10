use forge::plugins::StandardPlugins;
use forge::{App, AppConfig, ForgeError, TsSchema, WindowHandle};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, TsSchema)]
struct GreetRequest {
    name: String,
}

#[derive(Serialize, TsSchema)]
struct GreetReply {
    message: String,
    runtime: String,
}

async fn greet(
    cfg: AppConfig,
    window: WindowHandle,
    req: GreetRequest,
) -> Result<GreetReply, ForgeError> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ForgeError::bad_request(
            "NAME_EMPTY",
            "Enter a name before greeting.",
        ));
    }

    let reply = GreetReply {
        message: format!("Hello, {name}! Powered by FORGE + Svelte 5."),
        runtime: cfg.runtime.default.as_str().to_string(),
    };
    window.emit("greet.sent", &reply)?;
    Ok(reply)
}

fn build_app() -> App {
    App::new()
        .plugin(StandardPlugins)
        .command_typed("greet", greet)
}

fn main() -> forge::Result<()> {
    build_app().run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn greets_emits_event_and_enforces_permissions_headlessly() {
        let app = build_app().test_harness().expect("headless boot");
        app.assert_allowed("greet");
        app.assert_denied("shell.execute");

        let reply: serde_json::Value = app
            .invoke("greet", serde_json::json!({ "name": "FORGE" }))
            .await
            .expect("greet should succeed");
        assert!(reply["message"].as_str().unwrap().contains("Hello, FORGE!"));
        let emitted: serde_json::Value = app.assert_emitted("greet.sent");
        assert_eq!(emitted["message"], reply["message"]);
    }
}
