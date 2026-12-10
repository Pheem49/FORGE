use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use http::StatusCode;

use crate::config::Config;
use crate::error::ForgeError;
use crate::handler::{
    CommandEntry, CommandHandler, ErasedCommand, TypedCommandEntry, TypedCommandHandler,
};
use crate::{ConfigHook, ExitHook, SetupContext, SetupHook, ShutdownContext};

/// Read-only metadata passed to [`CommandMiddleware`] hooks for every IPC command invocation.
#[derive(Debug)]
pub struct CommandContext<'a> {
    /// Label of the window that initiated the IPC call (for example `"main"` or `"settings"`).
    pub window: &'a str,
    /// Full registered command name (for example `"notes.save"`).
    pub command: &'a str,
    /// `true` when the request body used `application/octet-stream` (`RawBytes`).
    pub is_binary: bool,
    /// `true` when the request opened a streaming `Channel<T>` (`X-Forge-Stream-Id`).
    pub is_stream: bool,
    /// Active application [`Config`].
    pub config: &'a Config,
}

/// Observable execution outcome passed to [`CommandMiddleware::after`].
#[derive(Debug, Clone)]
pub struct CommandOutcome {
    /// HTTP-equivalent status code returned by the command (`200`, `400`, `403`, `500`, etc.).
    pub status: StatusCode,
    /// Wall-clock duration spent inside the command handler (including middleware).
    pub duration: Duration,
    /// Structured FORGE error code if the command failed or panicked.
    pub error_code: Option<String>,
}

/// Cross-cutting command middleware seam registered via [`crate::App::layer`] or [`Router::layer`].
///
/// `before()` runs immediately after [`crate::manifest::PermissionsConfig`] checks pass and may
/// short-circuit execution by returning `Err(ForgeError)`. `after()` always runs once the
/// handler completes (including on errors or caught panics) for deterministic telemetry, audit
/// logging, or latency tracking.
///
/// When no middleware is registered, FORGE takes a zero-allocation fast path.
pub trait CommandMiddleware: Send + Sync + 'static {
    fn before(&self, _ctx: &CommandContext<'_>) -> std::result::Result<(), ForgeError> {
        Ok(())
    }

    fn after(&self, _ctx: &CommandContext<'_>, _outcome: &CommandOutcome) {}
}

/// Composable, Axum-style feature router for grouping commands, state, setup hooks, shutdown
/// hooks, and middleware before mounting onto [`crate::App`] via [`crate::App::nest`] or
/// [`crate::App::merge`].
#[derive(Default)]
pub struct Router {
    pub(crate) config_hooks: Vec<ConfigHook>,
    pub(crate) setup_hooks: Vec<SetupHook>,
    pub(crate) exit_hooks: Vec<ExitHook>,
    pub(crate) commands: Vec<(Cow<'static, str>, Arc<dyn ErasedCommand>)>,
    pub(crate) middlewares: Vec<Arc<dyn CommandMiddleware>>,
    pub(crate) invalid_prefixes: Vec<String>,
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a configuration hook applied during `App` startup.
    pub fn configure<F>(mut self, override_fn: F) -> Self
    where
        F: FnOnce(&mut Config) + Send + 'static,
    {
        self.config_hooks.push(Box::new(override_fn));
        self
    }

    /// Registers shared state `T` accessible to handlers via [`crate::State<T>`].
    pub fn state<T: Send + Sync + 'static>(self, value: T) -> Self {
        self.setup(move |ctx| {
            ctx.insert_state(value);
            Ok(())
        })
    }

    /// Registers a setup hook executed inside the primary host process.
    pub fn setup<F>(mut self, hook: F) -> Self
    where
        F: FnOnce(&mut SetupContext) -> crate::Result<()> + Send + 'static,
    {
        self.setup_hooks.push(Box::new(hook));
        self
    }

    /// Registers a graceful shutdown hook executed in LIFO order on app exit.
    pub fn on_exit<F>(mut self, hook: F) -> Self
    where
        F: FnOnce(&ShutdownContext) + Send + 'static,
    {
        self.exit_hooks.push(Box::new(hook));
        self
    }

    /// Attaches a [`CommandMiddleware`] layer executed around command handlers.
    pub fn layer(mut self, middleware: impl CommandMiddleware) -> Self {
        self.middlewares.push(Arc::new(middleware));
        self
    }

    /// Applies a [`crate::Plugin`] onto this router so feature modules can bundle plugin commands,
    /// state, setup hooks, and shutdown hooks before mounting via [`crate::App::merge`] or
    /// [`crate::App::nest`].
    pub fn plugin(mut self, plugin: impl crate::Plugin) -> Self {
        let staging = plugin.apply(crate::App::from_root(std::path::PathBuf::new()));
        self.config_hooks.extend(staging.config_hooks);
        self.setup_hooks.extend(staging.setup_hooks);
        self.exit_hooks.extend(staging.exit_hooks);
        self.commands.extend(staging.commands);
        self.middlewares.extend(staging.middlewares);
        self.invalid_prefixes.extend(staging.invalid_prefixes);
        self
    }

    /// Registers an untyped async command handler on this router.
    pub fn command<H, Marker>(mut self, name: impl Into<Cow<'static, str>>, handler: H) -> Self
    where
        H: CommandHandler<Marker>,
        Marker: 'static,
    {
        self.commands
            .push((name.into(), Arc::new(CommandEntry::new(handler))));
        self
    }

    /// Registers a typed async command handler (`TsSchema`) on this router.
    pub fn command_typed<H, Marker>(
        mut self,
        name: impl Into<Cow<'static, str>>,
        handler: H,
    ) -> Self
    where
        H: TypedCommandHandler<Marker>,
        Marker: 'static,
    {
        self.commands
            .push((name.into(), Arc::new(TypedCommandEntry::new(handler))));
        self
    }

    /// Nests `sub_router` under `prefix` (joining command names as `"{prefix}.{cmd}"`).
    ///
    /// Supports arbitrary multi-level nesting (for example `.nest("v1", Router::new().nest("notes", ...))`).
    pub fn nest(mut self, prefix: &str, sub_router: Router) -> Self {
        let trimmed = prefix.trim().trim_matches('.');
        if !is_valid_nest_prefix(trimmed) {
            self.invalid_prefixes.push(prefix.to_string());
        }
        self.invalid_prefixes.extend(sub_router.invalid_prefixes);
        self.config_hooks.extend(sub_router.config_hooks);
        self.setup_hooks.extend(sub_router.setup_hooks);
        self.exit_hooks.extend(sub_router.exit_hooks);
        self.middlewares.extend(sub_router.middlewares);
        for (name, cmd) in sub_router.commands {
            let child = name.trim_start_matches('.');
            let full = format!("{trimmed}.{child}");
            self.commands.push((Cow::Owned(full), cmd));
        }
        self
    }

    /// Merges all commands, state, hooks, and middleware from `other` into this router without prefixing.
    pub fn merge(mut self, other: Router) -> Self {
        self.invalid_prefixes.extend(other.invalid_prefixes);
        self.config_hooks.extend(other.config_hooks);
        self.setup_hooks.extend(other.setup_hooks);
        self.exit_hooks.extend(other.exit_hooks);
        self.middlewares.extend(other.middlewares);
        self.commands.extend(other.commands);
        self
    }
}

pub(crate) fn is_valid_nest_prefix(prefix: &str) -> bool {
    !prefix.is_empty()
        && !prefix.starts_with("__forge")
        && !prefix.contains('/')
        && !prefix.contains('\0')
        && !prefix.contains("..")
        && prefix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}
