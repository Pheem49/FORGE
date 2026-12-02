use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forge::plugins::{AppStore, LogPlugin, Logger, StorePlugin};
use forge::{
    App, AppConfig, AppHandle, Channel, DisplayInfo, ForgeError, State, Theme, VERSION,
    WindowHandle, impl_forge_schema,
};
use serde::{Deserialize, Serialize};

#[derive(Default)]
pub struct NotesState {
    notes: Mutex<BTreeMap<String, String>>,
    flushed_on_exit: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NoteKeyReq {
    pub title: String,
}
impl_forge_schema!(
    struct NoteKeyReq {
        title: String,
    }
);

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SaveNoteReq {
    pub title: String,
    pub body: String,
}
impl_forge_schema!(
    struct SaveNoteReq {
        title: String,
        body: String,
    }
);

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AssistantReq {
    pub prompt: String,
}
impl_forge_schema!(
    struct AssistantReq {
        prompt: String,
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct AssistantChunk {
    pub index: usize,
    pub token: String,
}
impl_forge_schema!(
    struct AssistantChunk {
        index: usize,
        token: String,
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct AssistantSummary {
    pub tokens: usize,
    pub cancelled: bool,
}
impl_forge_schema!(
    struct AssistantSummary {
        tokens: usize,
        cancelled: bool,
    }
);

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct StudioInfo {
    pub forge_version: String,
    pub runtime: String,
    pub theme: Theme,
    pub primary_display: Option<DisplayInfo>,
    pub log_dir: Option<String>,
}
impl_forge_schema!(struct StudioInfo {
    forge_version: String,
    runtime: String,
    theme: Theme,
    primary_display?: DisplayInfo,
    log_dir?: String,
});

async fn studio_info(
    cfg: AppConfig,
    win: WindowHandle,
    app: AppHandle,
    logger: State<Logger>,
) -> Result<StudioInfo, ForgeError> {
    Ok(StudioInfo {
        forge_version: VERSION.to_string(),
        runtime: cfg.runtime.default.as_str().to_string(),
        theme: win.theme(),
        primary_display: app.primary_display(),
        log_dir: logger.log_dir().map(|p| p.display().to_string()),
    })
}

async fn notes_list(state: State<NotesState>) -> Result<Vec<String>, ForgeError> {
    let guard = state.notes.lock().unwrap_or_else(|e| e.into_inner());
    Ok(guard.keys().cloned().collect())
}

async fn notes_read(
    state: State<NotesState>,
    req: NoteKeyReq,
) -> Result<Option<String>, ForgeError> {
    let guard = state.notes.lock().unwrap_or_else(|e| e.into_inner());
    Ok(guard.get(&req.title).cloned())
}

async fn notes_save(
    state: State<NotesState>,
    store: State<AppStore>,
    logger: State<Logger>,
    req: SaveNoteReq,
) -> Result<(), ForgeError> {
    if req.title.trim().is_empty() {
        return Err(ForgeError::bad_request(
            "NOTE_INVALID_TITLE",
            "note title cannot be empty",
        ));
    }
    {
        let mut guard = state.notes.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(req.title.clone(), req.body.clone());
    }
    let _ = store.set(
        format!("note:{}", req.title),
        serde_json::Value::String(req.body),
    );
    logger.info("studio::notes", format!("saved note '{}'", req.title));
    Ok(())
}

async fn notes_delete(
    state: State<NotesState>,
    store: State<AppStore>,
    req: NoteKeyReq,
) -> Result<bool, ForgeError> {
    let removed = {
        let mut guard = state.notes.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&req.title).is_some()
    };
    let _ = store.delete(&format!("note:{}", req.title));
    Ok(removed)
}

async fn assistant_stream(
    logger: State<Logger>,
    chan: Channel<AssistantChunk>,
    req: AssistantReq,
) -> Result<AssistantSummary, ForgeError> {
    logger.info("studio::assistant", "starting streaming outline");
    let tokens: Vec<String> = if req.prompt.trim().is_empty() {
        vec!["Enter".into(), "a".into(), "prompt.".into()]
    } else {
        req.prompt
            .split_whitespace()
            .map(|w| format!("{w} "))
            .collect()
    };

    for (index, token) in tokens.iter().enumerate() {
        if chan.is_cancelled() {
            return Ok(AssistantSummary {
                tokens: index,
                cancelled: true,
            });
        }
        chan.send(AssistantChunk {
            index,
            token: token.clone(),
        })?;
        tokio::select! {
            _ = chan.cancelled() => {
                return Ok(AssistantSummary {
                    tokens: index + 1,
                    cancelled: true,
                });
            }
            _ = tokio::time::sleep(Duration::from_millis(5)) => {}
        }
    }

    Ok(AssistantSummary {
        tokens: tokens.len(),
        cancelled: false,
    })
}

pub fn build_app(store_plugin: StorePlugin, log_plugin: LogPlugin) -> App {
    App::from_root(env!("CARGO_MANIFEST_DIR"))
        .state(NotesState::default())
        .plugin(store_plugin)
        .plugin(log_plugin)
        .command_typed("studio.info", studio_info)
        .command_typed("notes.list", notes_list)
        .command_typed("notes.read", notes_read)
        .command_typed("notes.save", notes_save)
        .command_typed("notes.delete", notes_delete)
        .command_typed("assistant.stream", assistant_stream)
        .on_exit(|ctx| {
            if let Some(notes) = ctx.state::<NotesState>() {
                notes
                    .flushed_on_exit
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
        })
}

fn main() -> forge::Result<()> {
    build_app(StorePlugin::new(), LogPlugin::new()).run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge::plugins::{LogSink, MemoryLogSink, MemoryStoreBackend};
    use serde_json::json;

    #[tokio::test]
    async fn forge_studio_end_to_end_dogfooding_workflow() {
        let store_backend = Arc::new(MemoryStoreBackend::new());
        let log_sink = Arc::new(MemoryLogSink::new());

        let app = build_app(
            StorePlugin::with_backend(store_backend.clone()),
            LogPlugin::with_sink(Arc::clone(&log_sink) as Arc<dyn LogSink>),
        )
        .configure(|cfg| {
            cfg.logging.to_stderr = false;
        })
        .headless()
        .unwrap();

        // 1. Studio info + Screen + Theme
        let info: StudioInfo = app.invoke_unit("studio.info").await.unwrap();
        assert_eq!(info.forge_version, VERSION);
        assert!(info.primary_display.is_some());

        app.invoke::<_, ()>("window.set_theme", json!({ "theme": "dark" }))
            .await
            .unwrap();
        let theme: Theme = app.invoke_unit("window.theme").await.unwrap();
        assert_eq!(theme, Theme::Dark);

        // 2. Notes CRUD backed by State + StorePlugin + LogPlugin
        app.invoke::<_, ()>(
            "notes.save",
            SaveNoteReq {
                title: "roadmap".into(),
                body: "# FORGE 1.0".into(),
            },
        )
        .await
        .unwrap();
        let list: Vec<String> = app.invoke_unit("notes.list").await.unwrap();
        assert_eq!(list, vec!["roadmap"]);
        let content: Option<String> = app
            .invoke(
                "notes.read",
                NoteKeyReq {
                    title: "roadmap".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(content.as_deref(), Some("# FORGE 1.0"));
        assert!(store_backend.snapshot().contains_key("note:roadmap"));

        // 3. Streaming IPC (`assistant.stream`)
        let (chunks, summary) = app
            .invoke_stream::<_, AssistantChunk, AssistantSummary>(
                "assistant.stream",
                AssistantReq {
                    prompt: "Ship FORGE 1.0".into(),
                },
            )
            .await;
        assert_eq!(
            summary.unwrap(),
            AssistantSummary {
                tokens: 3,
                cancelled: false
            }
        );
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].token, "Ship ");

        // 4. Native Context Menu
        app.invoke::<_, ()>(
            "window.show_context_menu",
            json!({
                "items": [{ "id": "new-note", "label": "New Note" }],
                "x": 40,
                "y": 60
            }),
        )
        .await
        .unwrap();
        assert!(app.last_context_menu("main").is_some());

        // 5. Graceful shutdown flushes logs & store
        app.shutdown();
        assert_eq!(log_sink.flush_count(), 1);
    }
}
