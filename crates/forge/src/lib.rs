pub(crate) mod cef_sandbox;
pub mod config;
pub mod error;
mod handler;
mod headless;
mod kernel;
pub mod manifest;
pub mod plugins;
pub mod router;
mod runtime;
pub(crate) mod sandbox;
pub mod schema;
pub mod single_instance;
pub mod stream;
pub(crate) mod util;
pub mod window_state;

pub use http;
pub use tokio;

/// SemVer version string of the `forge-app` runtime crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub use config::{
    AppConfig, AppMetaConfig, BundleConfig, CHROMIUM_MAJOR_VERSION, CefConfig, CefSandboxMode,
    CloseBehavior, Config, DEFAULT_CEF_VERSION, DevConfig, DisplayInfo, ExportedCommand,
    HttpConfig, LogLevel, LoggingConfig, MacOsSignConfig, Manifest, MenuConfig, MenuItemConfig,
    NamedTsType, PermissionMode, PermissionPreset, PermissionsConfig, RuntimeConfig, RuntimeEngine,
    RuntimeKind, RuntimeMatrixEntry, RuntimeResolution, RuntimeSource, ShellCommandRule,
    ShellConfig, SubmenuConfig, Theme, ThemePreference, TrayConfig, UpdaterConfig, WindowConfig,
    WindowPermissionOverride, WindowsSignConfig,
};
pub use error::{Error, ErrorKind, ForgeError, Result, codes};
#[cfg(feature = "derive")]
pub use forge_derive::TsSchema;
pub use handler::{
    CommandHandler, FromContext, Meta, RawBytes, State, TypedCommandHandler, TypedFromContext,
};
pub use headless::{HeadlessApp, IpcTraceEntry, RawResponse};
pub use router::{CommandContext, CommandMiddleware, CommandOutcome, Router};
pub use runtime::{AppHandle, WindowHandle, WindowOptions};
pub use schema::TsSchema;
pub use single_instance::{AcquireOutcome, SecondInstancePayload, SingleInstanceGuard};
pub use stream::Channel;
pub use window_state::{MonitorBounds, SavedWindowGeometry, WindowStateStore};

use std::borrow::Cow;
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use handler::{CommandEntry, ErasedCommand, StateMap, TypedCommandEntry};
use kernel::ForgeKernel;
use router::is_valid_nest_prefix;
use runtime::{HostCommand, ProcessDisposition, WindowRegistry};

pub(crate) type SetupHook = Box<dyn FnOnce(&mut SetupContext) -> Result<()> + Send + 'static>;
pub(crate) type ConfigHook = Box<dyn FnOnce(&mut Config) + Send + 'static>;
pub(crate) type ExitHook = Box<dyn FnOnce(&ShutdownContext) + Send + 'static>;

struct BuiltKernel {
    kernel: Arc<ForgeKernel>,
    commands_rx: tokio::sync::mpsc::UnboundedReceiver<HostCommand>,
    exit_hooks: Vec<ExitHook>,
    exported_list: Vec<ExportedCommand>,
}

/// Extension trait for grouping state initialization and commands into reusable modules.
pub trait Plugin {
    fn apply(self, app: App) -> App;
}

/// Context passed to [`App::on_exit`] and [`SetupContext::on_exit`] hooks during graceful shutdown,
/// after the native GUI event loop has exited and before FORGE's Tokio runtime is dropped.
pub struct ShutdownContext<'a> {
    states: &'a StateMap,
    config: &'a Config,
    tokio_handle: &'a tokio::runtime::Handle,
}

impl<'a> ShutdownContext<'a> {
    /// Looks up a previously registered shared state `T` (if present).
    pub fn state<T: Send + Sync + 'static>(&self) -> Option<State<T>> {
        self.states.get::<T>().map(State::from_arc)
    }

    /// Returns a read-only reference to the resolved [`Config`].
    pub fn config(&self) -> &Config {
        self.config
    }

    /// Blocks on an async cleanup future using FORGE's still-active Tokio runtime.
    pub fn block_on<F: Future>(&self, fut: F) -> F::Output {
        match tokio::runtime::Handle::try_current() {
            Ok(h) if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(|| self.tokio_handle.block_on(fut))
            }
            _ => self.tokio_handle.block_on(fut),
        }
    }
}

/// Context passed exclusively to [`App::setup`] hooks inside the primary host process.
/// Guaranteed never to run inside CEF helper subprocesses (`--type=renderer`, `--type=gpu-process`, etc.).
pub struct SetupContext<'a> {
    states: &'a mut StateMap,
    config: &'a Config,
    app_handle: AppHandle,
    window: WindowHandle,
    tokio_handle: &'a tokio::runtime::Handle,
    exit_hooks: &'a mut Vec<ExitHook>,
}

impl<'a> SetupContext<'a> {
    /// Registers shared application state `T` accessible to handlers via [`State<T>`].
    pub fn insert_state<T: Send + Sync + 'static>(&mut self, state: T) {
        self.states.insert(state);
    }

    /// Registers a graceful shutdown hook invoked in LIFO order after the GUI event loop exits.
    pub fn on_exit<F>(&mut self, hook: F)
    where
        F: FnOnce(&ShutdownContext) + Send + 'static,
    {
        self.exit_hooks.push(Box::new(hook));
    }

    /// Returns a read-only reference to the resolved [`Config`].
    pub fn config(&self) -> &Config {
        self.config
    }

    /// Returns an [`AppHandle`] capable of creating windows, broadcasting events, or configuring tray/menus.
    pub fn app_handle(&self) -> AppHandle {
        self.app_handle.clone()
    }

    /// Returns a thread-safe [`WindowHandle`] for the primary `"main"` window.
    pub fn window(&self) -> WindowHandle {
        self.window.clone()
    }

    /// Blocks on an async initialization future using FORGE's internal Tokio runtime.
    pub fn block_on<F: Future>(&self, fut: F) -> F::Output {
        tokio::task::block_in_place(|| self.tokio_handle.block_on(fut))
    }

    /// Spawns a background task tied to FORGE's Tokio runtime.
    pub fn spawn<F>(&self, task: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.tokio_handle.spawn(task)
    }
}

/// Primary deep module for building and running a FORGE desktop application.
pub struct App {
    root_dir: PathBuf,
    config_hooks: Vec<ConfigHook>,
    setup_hooks: Vec<SetupHook>,
    exit_hooks: Vec<ExitHook>,
    commands: Vec<(Cow<'static, str>, Arc<dyn ErasedCommand>)>,
    middlewares: Vec<Arc<dyn CommandMiddleware>>,
    invalid_prefixes: Vec<String>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        let root = std::env::var("FORGE_MANIFEST_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::from_root(root)
    }

    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root.into(),
            config_hooks: Vec::new(),
            setup_hooks: Vec::new(),
            exit_hooks: Vec::new(),
            commands: Vec::new(),
            middlewares: Vec::new(),
            invalid_prefixes: Vec::new(),
        }
    }

    pub fn configure<F>(mut self, override_fn: F) -> Self
    where
        F: FnOnce(&mut Config) + Send + 'static,
    {
        self.config_hooks.push(Box::new(override_fn));
        self
    }

    pub fn state<T: Send + Sync + 'static>(self, value: T) -> Self {
        self.setup(move |ctx| {
            ctx.insert_state(value);
            Ok(())
        })
    }

    pub fn setup<F>(mut self, hook: F) -> Self
    where
        F: FnOnce(&mut SetupContext) -> Result<()> + Send + 'static,
    {
        self.setup_hooks.push(Box::new(hook));
        self
    }

    /// Registers a graceful shutdown hook executed in LIFO order after the desktop event loop
    /// terminates (and before FORGE's Tokio runtime shuts down).
    pub fn on_exit<F>(mut self, hook: F) -> Self
    where
        F: FnOnce(&ShutdownContext) + Send + 'static,
    {
        self.exit_hooks.push(Box::new(hook));
        self
    }

    pub fn plugin(self, plugin: impl Plugin) -> Self {
        plugin.apply(self)
    }

    /// Attaches a cross-cutting [`CommandMiddleware`] layer executed around every IPC command.
    pub fn layer(mut self, middleware: impl CommandMiddleware) -> Self {
        self.middlewares.push(Arc::new(middleware));
        self
    }

    /// Mounts a composable [`Router`] under `prefix` (joining command names as `"{prefix}.{cmd}"`),
    /// merging all commands, state, setup/exit hooks, and middleware from `router`.
    pub fn nest(mut self, prefix: &str, router: Router) -> Self {
        let trimmed = prefix.trim().trim_matches('.');
        if !is_valid_nest_prefix(trimmed) {
            self.invalid_prefixes.push(prefix.to_string());
        }
        self.invalid_prefixes.extend(router.invalid_prefixes);
        self.config_hooks.extend(router.config_hooks);
        self.setup_hooks.extend(router.setup_hooks);
        self.exit_hooks.extend(router.exit_hooks);
        self.middlewares.extend(router.middlewares);
        for (name, cmd) in router.commands {
            let child = name.trim_start_matches('.');
            let full = format!("{trimmed}.{child}");
            self.commands.push((Cow::Owned(full), cmd));
        }
        self
    }

    /// Merges a composable [`Router`] into this application without prefixing its command names.
    pub fn merge(mut self, router: Router) -> Self {
        self.invalid_prefixes.extend(router.invalid_prefixes);
        self.config_hooks.extend(router.config_hooks);
        self.setup_hooks.extend(router.setup_hooks);
        self.exit_hooks.extend(router.exit_hooks);
        self.middlewares.extend(router.middlewares);
        self.commands.extend(router.commands);
        self
    }

    pub fn command<H, Marker>(mut self, name: impl Into<Cow<'static, str>>, handler: H) -> Self
    where
        H: CommandHandler<Marker>,
        Marker: 'static,
    {
        self.commands
            .push((name.into(), Arc::new(CommandEntry::new(handler))));
        self
    }

    /// Registers an async command handler whose request/response types implement [`TsSchema`],
    /// automatically exporting full TypeScript interfaces when `forge bindings` runs.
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

    pub fn run(self) -> Result<()> {
        let export_path = export_commands_env_path();
        let early_kind = Config::peek_runtime_kind(&self.root_dir);
        if export_path.is_none()
            && let ProcessDisposition::SubprocessExited(_code) = runtime::enter_process(early_kind)?
        {
            return Ok(());
        }

        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(Error::Config {
                path: None,
                message: "do not annotate `fn main()` with `#[tokio::main]`; FORGE manages its own Tokio runtime".into(),
            });
        }
        if export_path.is_none() && std::thread::current().name() != Some("main") {
            return Err(Error::NotMainThread);
        }

        let tokio_rt = build_tokio_runtime()?;
        let BuiltKernel {
            kernel,
            commands_rx,
            exit_hooks,
            exported_list,
        } = self.build_kernel(
            tokio_rt.handle().clone(),
            false,
            export_path.is_some(),
            false,
        )?;

        if let Some(dest) = export_path {
            write_exported_commands(&dest, &exported_list)?;
            drop(tokio_rt);
            return Ok(());
        }

        let active_kind = kernel.config.runtime.default;
        if active_kind != early_kind
            && let ProcessDisposition::SubprocessExited(_code) =
                runtime::enter_process(active_kind)?
        {
            drop(tokio_rt);
            return Ok(());
        }

        let _single_instance_guard = if kernel.config.app.single_instance {
            let lock_dir = SingleInstanceGuard::default_lock_dir();
            let args: Vec<String> = std::env::args().collect();
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let app_handle = AppHandle::new(Arc::clone(&kernel.registry));

            match SingleInstanceGuard::acquire(
                &lock_dir,
                &kernel.config.app.identifier,
                args,
                cwd,
                move |payload| {
                    if let Some(main_win) = app_handle.window("main") {
                        main_win.show();
                        main_win.focus();
                    }
                    app_handle.registry.dispatch_second_instance(&payload);
                    let _ = app_handle.emit_all("app:second-instance", payload);
                },
            )? {
                AcquireOutcome::Primary(guard) => Some(guard),
                AcquireOutcome::SecondaryForwarded => {
                    run_exit_hooks(&kernel, exit_hooks);
                    tokio_rt.shutdown_timeout(std::time::Duration::from_secs(5));
                    return Ok(());
                }
            }
        } else {
            None
        };

        let res = runtime::run_host(active_kind, Arc::clone(&kernel), commands_rx);
        run_exit_hooks(&kernel, exit_hooks);
        tokio_rt.shutdown_timeout(std::time::Duration::from_secs(5));
        res
    }

    pub fn headless(self) -> Result<HeadlessApp> {
        self.headless_inner(false)
    }

    /// Zero-friction headless test harness entrypoint: identical to [`App::headless`], except if
    /// `[app].assets` does not exist on disk and no in-memory assets were configured, FORGE
    /// automatically mounts a minimal in-memory `/index.html` so backend unit tests never fail
    /// with `AssetsNotFound`.
    pub fn test_harness(self) -> Result<HeadlessApp> {
        self.headless_inner(true)
    }

    fn headless_inner(self, fallback_memory_ui: bool) -> Result<HeadlessApp> {
        let export_path = export_commands_env_path();
        let (handle, owned_rt) = match tokio::runtime::Handle::try_current() {
            Ok(h) => (h, None),
            Err(_) => {
                let rt = build_tokio_runtime()?;
                (rt.handle().clone(), Some(rt))
            }
        };
        let BuiltKernel {
            kernel,
            commands_rx,
            exit_hooks,
            exported_list,
        } = self.build_kernel(handle, true, export_path.is_some(), fallback_memory_ui)?;
        if let Some(path) = &export_path {
            write_exported_commands(path, &exported_list)?;
        }
        Ok(HeadlessApp::new(
            kernel,
            commands_rx,
            exit_hooks,
            exported_list,
            owned_rt,
        ))
    }

    /// Returns the sorted list of registered commands (both user/plugin commands and built-ins)
    /// without starting a Tokio runtime or opening any native window.
    pub fn export_commands(&self) -> Result<Vec<ExportedCommand>> {
        if let Some(bad) = self.invalid_prefixes.first() {
            return Err(Error::Config {
                path: None,
                message: format!("invalid router nest prefix '{bad}'"),
            });
        }
        for (name, _) in &self.commands {
            validate_command_name(name)?;
        }
        Ok(self.collect_exported_commands())
    }

    fn collect_exported_commands(&self) -> Vec<ExportedCommand> {
        let mut user_set = std::collections::HashSet::with_capacity(self.commands.len());
        let mut full_map: HashMap<Cow<'static, str>, Arc<dyn ErasedCommand>> = HashMap::new();
        for (name, cmd) in &self.commands {
            user_set.insert(name.as_ref());
            full_map.insert(name.clone(), Arc::clone(cmd));
        }
        kernel::builtins::insert_builtin_commands(&mut full_map);
        build_exported_commands(&full_map, &user_set)
    }

    fn build_kernel(
        self,
        tokio_handle: tokio::runtime::Handle,
        is_headless: bool,
        exporting_commands: bool,
        fallback_memory_ui: bool,
    ) -> Result<BuiltKernel> {
        if let Some(bad) = self.invalid_prefixes.first() {
            return Err(Error::Config {
                path: None,
                message: format!("invalid router nest prefix '{bad}'"),
            });
        }

        let mut config = Config::load_from_root(&self.root_dir)?;
        for hook in self.config_hooks {
            hook(&mut config);
        }
        if (fallback_memory_ui || exporting_commands) && config.in_memory_assets.is_none() {
            let candidate = if config.app.assets.is_absolute() {
                config.app.assets.clone()
            } else {
                self.root_dir.join(&config.app.assets)
            };
            if !candidate.is_dir() {
                config.with_memory_asset(
                    "/index.html",
                    b"<!doctype html><html><head></head><body></body></html>".to_vec(),
                );
            }
        }
        for scheme in &config.app.schemes {
            if let Err(msg) = manifest::validate_custom_scheme(scheme) {
                return Err(Error::Config {
                    path: None,
                    message: msg,
                });
            }
        }

        let mut user_command_names: Vec<Cow<'static, str>> =
            Vec::with_capacity(self.commands.len());
        let mut command_map: HashMap<Cow<'static, str>, Arc<dyn ErasedCommand>> =
            HashMap::with_capacity(self.commands.len() + 16);
        for (name, cmd) in self.commands {
            validate_command_name(&name)?;
            if command_map.insert(name.clone(), cmd).is_some() {
                return match name {
                    Cow::Borrowed(s) => Err(Error::DuplicateCommand { command: s }),
                    Cow::Owned(s) => Err(Error::Config {
                        path: None,
                        message: format!("duplicate command '{s}'"),
                    }),
                };
            }
            user_command_names.push(name);
        }
        kernel::builtins::insert_builtin_commands(&mut command_map);

        let user_set: std::collections::HashSet<&str> =
            user_command_names.iter().map(Cow::as_ref).collect();
        let exported_list = build_exported_commands(&command_map, &user_set);

        let all_registered: Vec<&str> = command_map.keys().map(Cow::as_ref).collect();
        let user_refs: Vec<&str> = user_command_names.iter().map(Cow::as_ref).collect();
        let permissions = kernel::permissions::PermissionPolicy::compile(&config.permissions)?;
        let permission_warnings = if exporting_commands {
            Vec::new()
        } else {
            permissions.validate(&all_registered, &user_refs)?
        };
        for warn in &permission_warnings {
            eprintln!("[FORGE] warning: {warn}");
        }

        let (registry, commands_rx) = WindowRegistry::new(&config, is_headless);
        let app_handle = AppHandle::new(Arc::clone(&registry));
        let main_window = match registry.window_handle("main") {
            Some(w) => w,
            None => app_handle
                .create_window(
                    "main",
                    WindowOptions::from_window_config(&config.window).visible(false),
                )
                .map_err(|e| Error::Config {
                    path: None,
                    message: e.message,
                })?,
        };

        let mut states = StateMap::default();
        let mut exit_hooks = self.exit_hooks;
        {
            let _enter = tokio_handle.enter();
            let mut setup_ctx = SetupContext {
                states: &mut states,
                config: &config,
                app_handle,
                window: main_window,
                tokio_handle: &tokio_handle,
                exit_hooks: &mut exit_hooks,
            };
            for hook in self.setup_hooks {
                hook(&mut setup_ctx)?;
            }
        }

        for (cmd_name, cmd) in &command_map {
            for (type_id, type_name) in cmd.required_states() {
                if !states.contains_type_id(&type_id) {
                    return match cmd_name {
                        Cow::Borrowed(s) => Err(Error::MissingState {
                            command: s,
                            type_name,
                        }),
                        Cow::Owned(s) => Err(Error::Config {
                            path: None,
                            message: format!(
                                "command '{s}' requires State<{type_name}>, which was not registered"
                            ),
                        }),
                    };
                }
            }
        }

        let kernel = ForgeKernel::new(
            &self.root_dir,
            config,
            states,
            command_map,
            self.middlewares,
            permissions,
            permission_warnings,
            registry,
            tokio_handle,
        )?;

        Ok(BuiltKernel {
            kernel: Arc::new(kernel),
            commands_rx,
            exit_hooks,
            exported_list,
        })
    }
}

#[allow(clippy::ptr_arg)]
fn validate_command_name(name: &Cow<'static, str>) -> Result<()> {
    if name.trim().is_empty()
        || name.starts_with("__forge")
        || name.contains('/')
        || name.contains('\0')
    {
        return match name {
            Cow::Borrowed(s) => Err(Error::ReservedCommand { command: s }),
            Cow::Owned(s) => Err(Error::Config {
                path: None,
                message: format!("reserved or invalid command name '{s}'"),
            }),
        };
    }
    Ok(())
}

pub(crate) fn run_exit_hooks(kernel: &ForgeKernel, exit_hooks: Vec<ExitHook>) {
    kernel.streams.cancel_all();
    let ctx = ShutdownContext {
        states: &kernel.states,
        config: &kernel.config,
        tokio_handle: &kernel.tokio_handle,
    };
    for hook in exit_hooks.into_iter().rev() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            hook(&ctx);
        }));
    }
}

fn build_exported_commands(
    command_map: &HashMap<Cow<'static, str>, Arc<dyn ErasedCommand>>,
    user_set: &std::collections::HashSet<&str>,
) -> Vec<ExportedCommand> {
    let mut list: Vec<ExportedCommand> = command_map
        .iter()
        .map(|(name, cmd)| {
            let schema = cmd.schema_info();
            ExportedCommand {
                name: name.to_string(),
                builtin: !user_set.contains(name.as_ref()),
                payload_ts: schema.as_ref().map(|s| s.payload_ts.clone()),
                result_ts: schema.as_ref().map(|s| s.result_ts.clone()),
                stream_item_ts: schema.as_ref().and_then(|s| s.stream_item_ts.clone()),
                types: schema.map(|s| s.types).unwrap_or_default(),
            }
        })
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

fn export_commands_env_path() -> Option<PathBuf> {
    std::env::var("FORGE_EXPORT_COMMANDS")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
}

fn write_exported_commands(dest: &PathBuf, commands: &[ExportedCommand]) -> Result<()> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| {
            Error::Runtime(format!(
                "failed to create FORGE_EXPORT_COMMANDS parent directory '{}': {e}",
                parent.display()
            ))
        })?;
    }
    let json = serde_json::to_vec_pretty(commands)
        .map_err(|e| Error::Runtime(format!("failed to serialize exported commands: {e}")))?;
    std::fs::write(dest, json).map_err(|e| {
        Error::Runtime(format!(
            "failed to write FORGE_EXPORT_COMMANDS to '{}': {e}",
            dest.display()
        ))
    })
}

fn build_tokio_runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Runtime(format!("failed to initialize Tokio runtime: {e}")))
}
