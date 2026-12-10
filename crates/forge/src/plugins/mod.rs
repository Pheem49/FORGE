//! Built-in native desktop capability plugins implementing [`crate::Plugin`].

#[cfg(any(feature = "plugin-vault", feature = "plugin-http"))]
use std::sync::Arc;

#[cfg(any(feature = "plugin-vault", feature = "plugin-http"))]
type VaultLookupFn =
    dyn Fn(&str, &str) -> Result<Option<String>, crate::error::ForgeError> + Send + Sync;

/// Internal bridge inserted by `VaultPlugin` so `HttpPlugin` can resolve `${vault:<key>}` headers
/// inside the Rust host process without requiring compile-time coupling between features.
#[cfg(any(feature = "plugin-vault", feature = "plugin-http"))]
pub(crate) struct VaultSecretResolver {
    lookup: Arc<VaultLookupFn>,
}

#[cfg(any(feature = "plugin-vault", feature = "plugin-http"))]
impl VaultSecretResolver {
    #[cfg(feature = "plugin-vault")]
    pub(crate) fn new(
        lookup: impl Fn(&str, &str) -> Result<Option<String>, crate::error::ForgeError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            lookup: Arc::new(lookup),
        }
    }

    #[cfg(feature = "plugin-http")]
    pub(crate) fn get(
        &self,
        service: &str,
        key: &str,
    ) -> Result<Option<String>, crate::error::ForgeError> {
        (self.lookup)(service, key)
    }
}

#[cfg(feature = "plugin-autostart")]
pub mod autostart;
#[cfg(feature = "plugin-clipboard")]
pub mod clipboard;
#[cfg(feature = "plugin-deep-link")]
pub mod deep_link;
#[cfg(feature = "plugin-dialog")]
pub mod dialog;
#[cfg(feature = "plugin-fs")]
pub mod fs;
#[cfg(feature = "plugin-http")]
pub mod http_client;
#[cfg(feature = "plugin-log")]
pub mod log;
#[cfg(feature = "plugin-notification")]
pub mod notification;
#[cfg(feature = "plugin-opener")]
pub mod opener;
#[cfg(feature = "plugin-shell")]
pub mod shell;
#[cfg(feature = "plugin-shortcut")]
pub mod shortcut;
#[cfg(feature = "plugin-sidecar")]
pub mod sidecar;
#[cfg(feature = "plugin-sqlite")]
pub mod sqlite;
#[cfg(feature = "plugin-store")]
pub mod store;
#[cfg(feature = "plugin-updater")]
pub mod updater;
#[cfg(feature = "plugin-vault")]
pub mod vault;

#[cfg(feature = "plugin-autostart")]
pub use autostart::{
    AutostartBackend, AutostartPlugin, AutostartSpec, MemoryAutostartBackend, OsAutostartBackend,
};
#[cfg(feature = "plugin-clipboard")]
pub use clipboard::ClipboardPlugin;
#[cfg(feature = "plugin-deep-link")]
pub use deep_link::DeepLinkPlugin;
#[cfg(feature = "plugin-dialog")]
pub use dialog::DialogPlugin;
#[cfg(feature = "plugin-fs")]
pub use fs::AppFsPlugin;
#[cfg(feature = "plugin-http")]
pub use http_client::{
    HttpPlugin, HttpRequestReq, HttpResponseRes, HttpStreamEvent, HttpStreamReq, HttpStreamSummary,
    HttpTransport, MemoryHttpTransport, RawHttpResponse, StreamedHttpResponse, UreqHttpTransport,
    ValidatedHttpRequest,
};
#[cfg(feature = "plugin-log")]
pub use log::{
    LogEntry, LogPathRes, LogPlugin, LogRecentReq, LogSink, LogWriteReq, Logger, MemoryLogSink,
    RollingFileLogSink,
};
#[cfg(feature = "plugin-notification")]
pub use notification::NotificationPlugin;
#[cfg(feature = "plugin-opener")]
pub use opener::{OpenerPlugin, OsUrlOpener, RecordedUrlOpener, UrlOpener};
#[cfg(feature = "plugin-shell")]
pub use shell::{
    OsShellExecutor, RecordedShellExecutor, ResolvedShellCall, ShellExecutor, ShellOutput,
    ShellPlugin, ShellSpawnResult, ShellStreamEvent, ShellStreamSummary,
};
#[cfg(feature = "plugin-shortcut")]
pub use shortcut::{GlobalShortcutPlugin, HostShortcutBackend, ShortcutBackend};
#[cfg(feature = "plugin-sidecar")]
pub use sidecar::{
    ManagedProcess, MemorySidecarBackend, OsSidecarBackend, ResolvedSidecarLaunch, SidecarBackend,
    SidecarLogCallback, SidecarLogEvent, SidecarManager, SidecarNameReq, SidecarPlugin,
    SidecarSpec, SidecarStartReq, SidecarStatus,
};
#[cfg(feature = "plugin-sqlite")]
pub use sqlite::{
    AppDb, SqlExecuteReq, SqlExecuteRes, SqlParam, SqlQueryReq, SqlQueryRes, SqlStatement,
    SqlTransactionReq, SqlTransactionRes, SqliteMigration, SqlitePlugin, VectorSearchHit,
    VectorSearchReq, cosine_similarity, decode_f32_embedding, encode_f32_embedding,
};
#[cfg(feature = "plugin-store")]
pub use store::{
    AppStore, FileStoreBackend, MemoryStoreBackend, StoreBackend, StoreKeyReq, StorePlugin,
    StoreSetReq,
};
#[cfg(feature = "plugin-updater")]
pub use updater::{
    ApplyOutcome, AvailableUpdate, MemoryUpdateTransport, OsUpdateApplier, UpdateApplier,
    UpdateTransport, UpdaterPlugin, UreqUpdateTransport,
};
#[cfg(feature = "plugin-vault")]
pub use vault::{MemoryVaultStore, OsKeyringStore, VaultPlugin, VaultStore};

/// Convenience bundle registering all enabled built-in FORGE desktop plugins
/// (`DialogPlugin`, `ClipboardPlugin`, `NotificationPlugin`, `AppFsPlugin`,
/// `OpenerPlugin`, `DeepLinkPlugin`, `GlobalShortcutPlugin`, `UpdaterPlugin`,
/// `VaultPlugin`, and `ShellPlugin`).
#[derive(Default, Clone, Copy)]
pub struct StandardPlugins;

impl crate::Plugin for StandardPlugins {
    fn apply(self, app: crate::App) -> crate::App {
        #[allow(unused_mut)]
        let mut app = app;
        #[cfg(feature = "plugin-dialog")]
        {
            app = app.plugin(DialogPlugin::new());
        }
        #[cfg(feature = "plugin-clipboard")]
        {
            app = app.plugin(ClipboardPlugin::new());
        }
        #[cfg(feature = "plugin-notification")]
        {
            app = app.plugin(NotificationPlugin::new());
        }
        #[cfg(feature = "plugin-fs")]
        {
            app = app.plugin(AppFsPlugin::new());
        }
        #[cfg(feature = "plugin-opener")]
        {
            app = app.plugin(OpenerPlugin::new());
        }
        #[cfg(feature = "plugin-deep-link")]
        {
            app = app.plugin(DeepLinkPlugin::new());
        }
        #[cfg(feature = "plugin-shortcut")]
        {
            app = app.plugin(GlobalShortcutPlugin::new());
        }
        #[cfg(feature = "plugin-updater")]
        {
            app = app.plugin(UpdaterPlugin::new());
        }
        #[cfg(feature = "plugin-vault")]
        {
            app = app.plugin(VaultPlugin::new());
        }
        #[cfg(feature = "plugin-shell")]
        {
            app = app.plugin(ShellPlugin::new());
        }
        #[cfg(feature = "plugin-log")]
        {
            app = app.plugin(LogPlugin::new());
        }
        #[cfg(feature = "plugin-store")]
        {
            app = app.plugin(StorePlugin::new());
        }
        #[cfg(feature = "plugin-autostart")]
        {
            app = app.plugin(AutostartPlugin::new());
        }
        #[cfg(feature = "plugin-http")]
        {
            app = app.plugin(HttpPlugin::new());
        }
        app
    }
}
