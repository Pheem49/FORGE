use forge::{App, AppConfig, ForgeError, TsSchema};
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

async fn greet(cfg: AppConfig, req: GreetRequest) -> Result<GreetReply, ForgeError> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ForgeError::bad_request(
            "NAME_EMPTY",
            "Enter a name before greeting.",
        ));
    }

    Ok(GreetReply {
        message: format!("Hello, {name}! Built with FORGE."),
        runtime: cfg.runtime.default.as_str().to_string(),
    })
}

fn build_app() -> App {
    App::new().command_typed("greet", greet)
}

fn main() -> forge::Result<()> {
    build_app().run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn greets_and_enforces_validation_and_permissions_headlessly() {
        let app = build_app().test_harness().expect("headless boot");
        app.assert_allowed("greet");
        app.assert_denied("shell.execute");

        let reply: serde_json::Value = app
            .invoke("greet", serde_json::json!({ "name": "FORGE" }))
            .await
            .expect("greet should succeed");
        assert!(reply["message"].as_str().unwrap().contains("Hello, FORGE!"));

        let err = app
            .invoke::<_, serde_json::Value>("greet", serde_json::json!({ "name": "   " }))
            .await
            .expect_err("blank name should fail");
        assert_eq!(err.code, "NAME_EMPTY");
    }
}
