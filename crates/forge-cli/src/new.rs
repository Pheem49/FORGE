use std::fs;
use std::path::{Path, PathBuf};

use crate::{CliError, NewRuntimeStrategy, Result, TemplateChoice};

// Vanilla starter template
const VANILLA_FORGE_TOML: &str = include_str!("../templates/vanilla/forge.toml.tmpl");
const VANILLA_CARGO_TOML: &str = include_str!("../templates/vanilla/Cargo.toml.tmpl");
const VANILLA_GITIGNORE: &str = include_str!("../templates/vanilla/gitignore.tmpl");
const VANILLA_MAIN_RS: &str = include_str!("../templates/vanilla/src/main.rs");
const VANILLA_INDEX_HTML: &str = include_str!("../templates/vanilla/ui/index.html");
const VANILLA_STYLE_CSS: &str = include_str!("../templates/vanilla/ui/style.css");
const VANILLA_MAIN_JS: &str = include_str!("../templates/vanilla/ui/main.js");

// React (Vite + TypeScript) starter template
const REACT_FORGE_TOML: &str = include_str!("../templates/react/forge.toml.tmpl");
const REACT_CARGO_TOML: &str = include_str!("../templates/react/Cargo.toml.tmpl");
const REACT_GITIGNORE: &str = include_str!("../templates/react/gitignore.tmpl");
const REACT_PACKAGE_JSON: &str = include_str!("../templates/react/package.json.tmpl");
const REACT_VITE_CONFIG: &str = include_str!("../templates/react/vite.config.ts");
const REACT_TSCONFIG: &str = include_str!("../templates/react/tsconfig.json");
const REACT_INDEX_HTML: &str = include_str!("../templates/react/index.html");
const REACT_MAIN_RS: &str = include_str!("../templates/react/src/main.rs");
const REACT_FORGE_DTS: &str = include_str!("../templates/react/src-ui/forge.d.ts");
const REACT_MAIN_TSX: &str = include_str!("../templates/react/src-ui/main.tsx");
const REACT_APP_TSX: &str = include_str!("../templates/react/src-ui/App.tsx");
const REACT_STYLE_CSS: &str = include_str!("../templates/react/src-ui/style.css");

// Vue 3 (Vite + TypeScript) starter template
const VUE_FORGE_TOML: &str = include_str!("../templates/vue/forge.toml.tmpl");
const VUE_CARGO_TOML: &str = include_str!("../templates/vue/Cargo.toml.tmpl");
const VUE_GITIGNORE: &str = include_str!("../templates/vue/gitignore.tmpl");
const VUE_PACKAGE_JSON: &str = include_str!("../templates/vue/package.json.tmpl");
const VUE_VITE_CONFIG: &str = include_str!("../templates/vue/vite.config.ts");
const VUE_TSCONFIG: &str = include_str!("../templates/vue/tsconfig.json");
const VUE_INDEX_HTML: &str = include_str!("../templates/vue/index.html");
const VUE_MAIN_RS: &str = include_str!("../templates/vue/src/main.rs");
const VUE_FORGE_DTS: &str = include_str!("../templates/vue/src-ui/forge.d.ts");
const VUE_ENV_DTS: &str = include_str!("../templates/vue/src-ui/env.d.ts");
const VUE_MAIN_TS: &str = include_str!("../templates/vue/src-ui/main.ts");
const VUE_APP_VUE: &str = include_str!("../templates/vue/src-ui/App.vue");
const VUE_STYLE_CSS: &str = include_str!("../templates/vue/src-ui/style.css");

// Svelte 5 (Vite + TypeScript) starter template
const SVELTE_FORGE_TOML: &str = include_str!("../templates/svelte/forge.toml.tmpl");
const SVELTE_CARGO_TOML: &str = include_str!("../templates/svelte/Cargo.toml.tmpl");
const SVELTE_GITIGNORE: &str = include_str!("../templates/svelte/gitignore.tmpl");
const SVELTE_PACKAGE_JSON: &str = include_str!("../templates/svelte/package.json.tmpl");
const SVELTE_VITE_CONFIG: &str = include_str!("../templates/svelte/vite.config.ts");
const SVELTE_SVELTE_CONFIG: &str = include_str!("../templates/svelte/svelte.config.js");
const SVELTE_TSCONFIG: &str = include_str!("../templates/svelte/tsconfig.json");
const SVELTE_INDEX_HTML: &str = include_str!("../templates/svelte/index.html");
const SVELTE_MAIN_RS: &str = include_str!("../templates/svelte/src/main.rs");
const SVELTE_FORGE_DTS: &str = include_str!("../templates/svelte/src-ui/forge.d.ts");
const SVELTE_MAIN_TS: &str = include_str!("../templates/svelte/src-ui/main.ts");
const SVELTE_APP_SVELTE: &str = include_str!("../templates/svelte/src-ui/App.svelte");
const SVELTE_STYLE_CSS: &str = include_str!("../templates/svelte/src-ui/style.css");

// Local-First AI Workbench (SQLite FTS5 + Zero-Key-Leak SSE + React + TS) starter template
const AI_LOCAL_FORGE_TOML: &str = include_str!("../templates/ai-local/forge.toml.tmpl");
const AI_LOCAL_CARGO_TOML: &str = include_str!("../templates/ai-local/Cargo.toml.tmpl");
const AI_LOCAL_GITIGNORE: &str = include_str!("../templates/ai-local/gitignore.tmpl");
const AI_LOCAL_PACKAGE_JSON: &str = include_str!("../templates/ai-local/package.json.tmpl");
const AI_LOCAL_VITE_CONFIG: &str = include_str!("../templates/ai-local/vite.config.ts");
const AI_LOCAL_TSCONFIG: &str = include_str!("../templates/ai-local/tsconfig.json");
const AI_LOCAL_INDEX_HTML: &str = include_str!("../templates/ai-local/index.html");
const AI_LOCAL_MAIN_RS: &str = include_str!("../templates/ai-local/src/main.rs");
const AI_LOCAL_FORGE_DTS: &str = include_str!("../templates/ai-local/src-ui/forge.d.ts");
const AI_LOCAL_MAIN_TSX: &str = include_str!("../templates/ai-local/src-ui/main.tsx");
const AI_LOCAL_APP_TSX: &str = include_str!("../templates/ai-local/src-ui/App.tsx");
const AI_LOCAL_STYLE_CSS: &str = include_str!("../templates/ai-local/src-ui/style.css");

#[derive(Debug, Clone)]
pub struct NewOptions {
    pub target_dir: PathBuf,
    pub template: TemplateChoice,
    pub runtime: NewRuntimeStrategy,
    pub ci: bool,
    pub ai: bool,
    pub forge_path: Option<PathBuf>,
}

/// Renders a concise, tailored `AGENTS.md` guide for AI coding agents working in this FORGE project.
pub fn render_agent_guide_md(
    app_name: &str,
    strategy: NewRuntimeStrategy,
    uses_npm: bool,
) -> String {
    let ui_dir = if uses_npm { "src-ui/" } else { "ui/" };
    format!(
        r#"# {app_name} — AI Coding Agent Guide (FORGE)

This desktop application is built on **FORGE** (*Axum-style Rust backend + dual WebView/Chromium UI*).

## Architecture & Conventions
- **Single Entrypoint:** Keep application assembly inside `fn build_app() -> forge::App` (`src/main.rs`) so both `fn main()` and headless `#[tokio::test]` suites exercise the exact same kernel, middleware, permissions, and plugins.
- **Modular Routes:** Group feature commands with `forge::Router::new().command_typed(...)` and mount via `App::nest("feature", router)`.
- **Typed IPC:** Annotate request/response DTOs with `#[derive(Serialize, Deserialize, TsSchema)]` and register handlers via `.command_typed(...)`. Run `forge bindings` after changing command signatures.
- **Permissions:** All commands are deny-by-default under `[permissions]` in `forge.toml`. Whenever you add a new command, allow it in `forge.toml` (or run `forge permissions init`).
- **Runtime Strategy:** `{strategy}` (inspect with `forge runtime`). Frontend lives in `{ui_dir}`.

## Fast Verification Loop (Zero GUI Required)
Always verify changes in `< 1 second` without launching a GUI window:
```bash
# 1. Regenerate TypeScript command bindings if Rust signatures changed
forge bindings

# 2. Run the single-command deterministic verification loop (permissions + bindings + headless tests)
forge verify --json

# 3. Inspect commands, permissions coverage, and runtime matrix in one JSON call
forge inspect --json
```

Write new backend tests against `build_app().test_harness()` using `app.invoke(...)`, `app.assert_emitted::<T>(...)`, `app.assert_allowed(...)`, `app.assert_denied(...)`, and `app.ipc_trace()`.
"#,
        strategy = strategy.as_str(),
    )
}

/// Renders the declarative `[runtime]` TOML block for `webview`, `cef`, or `hybrid`.
pub fn render_runtime_section(strategy: NewRuntimeStrategy) -> &'static str {
    match strategy {
        NewRuntimeStrategy::Webview => "[runtime]\ndefault = \"webview\"",
        NewRuntimeStrategy::Cef => "[runtime]\ndefault = \"cef\"",
        NewRuntimeStrategy::Hybrid => {
            "[runtime]\ndefault = \"webview\"\n# Per-OS Hybrid Runtime: lightweight OS WebViews on Windows & macOS,\n# self-contained Chromium CEF on Linux (zero WebKitGTK dependency).\nlinux = \"cef\"\nwindows = \"webview\"\nmacos = \"webview\""
        }
    }
}

/// Renders a ready-to-push `.github/workflows/release.yml` tailored to `strategy` and `template`.
pub fn render_release_workflow_yaml(
    app_name: &str,
    strategy: NewRuntimeStrategy,
    uses_npm: bool,
) -> String {
    let cef_ver = forge::manifest::DEFAULT_CEF_VERSION;
    let cef_crate = cef_ver.split('+').next().unwrap_or(cef_ver);
    let linux_uses_cef = matches!(
        strategy,
        NewRuntimeStrategy::Hybrid | NewRuntimeStrategy::Cef
    );
    let macos_universal = !matches!(strategy, NewRuntimeStrategy::Cef);
    let linux_apt = if linux_uses_cef {
        "libgtk-3-dev libayatana-appindicator3-dev libnss3 libatk1.0-0 libatk-bridge2.0-0 libcups2 libdrm2 libxkbcommon0 libxcomposite1 libxdamage1 libxfixes3 libxrandr2 libgbm1 libasound2t64 patchelf dpkg-dev"
    } else {
        "libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev patchelf dpkg-dev"
    };
    let node_step = if uses_npm {
        "      - uses: actions/setup-node@v4\n        with:\n          node-version: \"22\"\n      - name: Install frontend dependencies\n        run: npm ci\n"
    } else {
        ""
    };
    let cef_cache_step = match strategy {
        NewRuntimeStrategy::Webview => String::new(),
        NewRuntimeStrategy::Hybrid => format!(
            "      - name: Cache Chromium CEF SDK (Linux)\n        if: runner.os == 'Linux'\n        uses: actions/cache@v4\n        with:\n          path: ~/.cache/forge/cef\n          key: forge-cef-linux-{cef_crate}-${{{{ runner.arch }}}}\n"
        ),
        NewRuntimeStrategy::Cef => format!(
            "      - name: Cache Chromium CEF SDK\n        uses: actions/cache@v4\n        with:\n          path: |\n            ~/.cache/forge/cef\n            ~/Library/Caches/forge/cef\n            ~/AppData/Local/forge/cef\n          key: forge-cef-${{{{ runner.os }}}}-{cef_crate}-${{{{ runner.arch }}}}\n"
        ),
    };
    let macos_flag = if macos_universal { " --universal" } else { "" };

    format!(
        r#"name: Release ({app_name})

on:
  push:
    tags:
      - "v*"
  workflow_dispatch:

permissions:
  contents: write

jobs:
  build:
    name: Package (${{{{ matrix.os }}}})
    strategy:
      fail-fast: false
      matrix:
        include:
          - os: ubuntu-24.04
            key: linux-x86_64
          - os: windows-latest
            key: windows-x86_64
          - os: macos-latest
            key: macos-arm64
    runs-on: ${{{{ matrix.os }}}}
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - uses: Swatinem/rust-cache@v2
{node_step}{cef_cache_step}      - name: Install Linux dependencies
        if: runner.os == 'Linux'
        run: |
          sudo apt-get update
          sudo apt-get install -y {linux_apt}
      - name: Install FORGE CLI
        run: cargo install forge-app-cli --locked
      - name: Inspect resolved host runtime
        run: forge runtime
      - name: Build & sign OS bundles
        env:
          FORGE_UPDATER_PRIVATE_KEY: ${{{{ secrets.FORGE_UPDATER_PRIVATE_KEY }}}}
          FORGE_UPDATER_BASE_URL: https://github.com/${{{{ github.repository }}}}/releases/download/${{{{ github.ref_name }}}}
        run: |
          if [ "${{{{ runner.os }}}}" = "macOS" ]; then
            forge build --format all{macos_flag} --out-dir dist/${{{{ matrix.key }}}}
          else
            forge build --format all --out-dir dist/${{{{ matrix.key }}}}
          fi
        shell: bash
      - uses: actions/upload-artifact@v4
        with:
          name: dist-${{{{ matrix.key }}}}
          path: dist/${{{{ matrix.key }}}}/*.*

  publish:
    name: Merge Updater Manifest & Publish Release
    needs: [build]
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/download-artifact@v4
        with:
          path: release-artifacts
      - uses: dtolnay/rust-toolchain@stable
      - name: Install FORGE CLI
        run: cargo install forge-app-cli --locked
      - name: Merge per-OS signed latest.json manifests (if present)
        run: |
          shopt -s nullglob
          MANIFESTS=(release-artifacts/*/latest.json)
          if [ "${{#MANIFESTS[@]}}" -gt 0 ]; then
            forge signer merge "${{MANIFESTS[@]}}" --out release-artifacts/latest.json
          fi
      - name: Attach artifacts to GitHub Release
        if: startsWith(github.ref, 'refs/tags/v')
        uses: softprops/action-gh-release@v2
        with:
          files: |
            release-artifacts/*/*.*
            release-artifacts/latest.json
"#
    )
}

/// Scaffolds a new FORGE application directory from the requested starter template.
pub fn create_project(opts: &NewOptions) -> Result<PathBuf> {
    if opts.target_dir.exists() {
        return Err(CliError::InvalidArgument(format!(
            "destination '{}' already exists",
            opts.target_dir.display()
        )));
    }

    let raw_name = opts
        .target_dir
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            CliError::InvalidArgument(format!(
                "cannot infer project name from '{}'",
                opts.target_dir.display()
            ))
        })?;

    let crate_name = sanitize_crate_name(raw_name)?;
    let app_slug: String = crate_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let app_title = humanize_title(&crate_name);
    let forge_dep_spec = resolve_forge_dep_spec(opts.forge_path.as_deref());
    let runtime_section = render_runtime_section(opts.runtime);

    let apply = |tmpl: &str| -> String {
        tmpl.replace("{{APP_NAME}}", &crate_name)
            .replace("{{CRATE_NAME}}", &crate_name)
            .replace("{{APP_SLUG}}", &app_slug)
            .replace("{{APP_TITLE}}", &app_title)
            .replace("{{RUNTIME_SECTION}}", runtime_section)
            .replace("{{FORGE_DEP_SPEC}}", &forge_dep_spec)
    };

    match opts.template {
        TemplateChoice::Vanilla => {
            write_vanilla_project(&opts.target_dir, &apply)?;
        }
        TemplateChoice::React => {
            write_react_project(&opts.target_dir, &apply)?;
        }
        TemplateChoice::Vue => {
            write_vue_project(&opts.target_dir, &apply)?;
        }
        TemplateChoice::Svelte => {
            write_svelte_project(&opts.target_dir, &apply)?;
        }
        TemplateChoice::AiLocal => {
            write_ai_local_project(&opts.target_dir, &apply)?;
        }
    }

    if opts.ci {
        let workflow_dir = opts.target_dir.join(".github").join("workflows");
        fs::create_dir_all(&workflow_dir).map_err(|e| CliError::Io {
            path: workflow_dir.clone(),
            message: format!("failed to create .github/workflows directory: {e}"),
        })?;
        let yaml =
            render_release_workflow_yaml(&crate_name, opts.runtime, opts.template.uses_npm());
        write_text(&workflow_dir.join("release.yml"), &yaml)?;
    }

    if opts.ai {
        let guide = render_agent_guide_md(&crate_name, opts.runtime, opts.template.uses_npm());
        write_text(&opts.target_dir.join("AGENTS.md"), &guide)?;
    }

    Ok(opts.target_dir.clone())
}

fn write_vanilla_project(root: &Path, apply: &dyn Fn(&str) -> String) -> Result<()> {
    let src_dir = root.join("src");
    let ui_dir = root.join("ui");
    create_dir(&src_dir)?;
    create_dir(&ui_dir)?;

    write_text(&root.join("forge.toml"), &apply(VANILLA_FORGE_TOML))?;
    write_text(&root.join("Cargo.toml"), &apply(VANILLA_CARGO_TOML))?;
    write_text(&root.join(".gitignore"), VANILLA_GITIGNORE)?;
    write_text(&src_dir.join("main.rs"), VANILLA_MAIN_RS)?;
    write_text(&ui_dir.join("index.html"), &apply(VANILLA_INDEX_HTML))?;
    write_text(&ui_dir.join("style.css"), VANILLA_STYLE_CSS)?;
    write_text(&ui_dir.join("main.js"), VANILLA_MAIN_JS)?;

    Ok(())
}

fn write_react_project(root: &Path, apply: &dyn Fn(&str) -> String) -> Result<()> {
    let src_dir = root.join("src");
    let src_ui_dir = root.join("src-ui");
    create_dir(&src_dir)?;
    create_dir(&src_ui_dir)?;

    write_text(&root.join("forge.toml"), &apply(REACT_FORGE_TOML))?;
    write_text(&root.join("Cargo.toml"), &apply(REACT_CARGO_TOML))?;
    write_text(&root.join(".gitignore"), REACT_GITIGNORE)?;
    write_text(&root.join("package.json"), &apply(REACT_PACKAGE_JSON))?;
    write_text(&root.join("vite.config.ts"), REACT_VITE_CONFIG)?;
    write_text(&root.join("tsconfig.json"), REACT_TSCONFIG)?;
    write_text(&root.join("index.html"), &apply(REACT_INDEX_HTML))?;
    write_text(&src_dir.join("main.rs"), REACT_MAIN_RS)?;
    write_text(&src_ui_dir.join("forge.d.ts"), REACT_FORGE_DTS)?;
    write_text(&src_ui_dir.join("main.tsx"), REACT_MAIN_TSX)?;
    write_text(&src_ui_dir.join("App.tsx"), &apply(REACT_APP_TSX))?;
    write_text(&src_ui_dir.join("style.css"), REACT_STYLE_CSS)?;

    Ok(())
}

fn write_vue_project(root: &Path, apply: &dyn Fn(&str) -> String) -> Result<()> {
    let src_dir = root.join("src");
    let src_ui_dir = root.join("src-ui");
    create_dir(&src_dir)?;
    create_dir(&src_ui_dir)?;

    write_text(&root.join("forge.toml"), &apply(VUE_FORGE_TOML))?;
    write_text(&root.join("Cargo.toml"), &apply(VUE_CARGO_TOML))?;
    write_text(&root.join(".gitignore"), VUE_GITIGNORE)?;
    write_text(&root.join("package.json"), &apply(VUE_PACKAGE_JSON))?;
    write_text(&root.join("vite.config.ts"), VUE_VITE_CONFIG)?;
    write_text(&root.join("tsconfig.json"), VUE_TSCONFIG)?;
    write_text(&root.join("index.html"), &apply(VUE_INDEX_HTML))?;
    write_text(&src_dir.join("main.rs"), VUE_MAIN_RS)?;
    write_text(&src_ui_dir.join("forge.d.ts"), VUE_FORGE_DTS)?;
    write_text(&src_ui_dir.join("env.d.ts"), VUE_ENV_DTS)?;
    write_text(&src_ui_dir.join("main.ts"), VUE_MAIN_TS)?;
    write_text(&src_ui_dir.join("App.vue"), &apply(VUE_APP_VUE))?;
    write_text(&src_ui_dir.join("style.css"), VUE_STYLE_CSS)?;

    Ok(())
}

fn write_svelte_project(root: &Path, apply: &dyn Fn(&str) -> String) -> Result<()> {
    let src_dir = root.join("src");
    let src_ui_dir = root.join("src-ui");
    create_dir(&src_dir)?;
    create_dir(&src_ui_dir)?;

    write_text(&root.join("forge.toml"), &apply(SVELTE_FORGE_TOML))?;
    write_text(&root.join("Cargo.toml"), &apply(SVELTE_CARGO_TOML))?;
    write_text(&root.join(".gitignore"), SVELTE_GITIGNORE)?;
    write_text(&root.join("package.json"), &apply(SVELTE_PACKAGE_JSON))?;
    write_text(&root.join("vite.config.ts"), SVELTE_VITE_CONFIG)?;
    write_text(&root.join("svelte.config.js"), SVELTE_SVELTE_CONFIG)?;
    write_text(&root.join("tsconfig.json"), SVELTE_TSCONFIG)?;
    write_text(&root.join("index.html"), &apply(SVELTE_INDEX_HTML))?;
    write_text(&src_dir.join("main.rs"), SVELTE_MAIN_RS)?;
    write_text(&src_ui_dir.join("forge.d.ts"), SVELTE_FORGE_DTS)?;
    write_text(&src_ui_dir.join("main.ts"), SVELTE_MAIN_TS)?;
    write_text(&src_ui_dir.join("App.svelte"), &apply(SVELTE_APP_SVELTE))?;
    write_text(&src_ui_dir.join("style.css"), SVELTE_STYLE_CSS)?;

    Ok(())
}

fn write_ai_local_project(root: &Path, apply: &dyn Fn(&str) -> String) -> Result<()> {
    let src_dir = root.join("src");
    let src_ui_dir = root.join("src-ui");
    create_dir(&src_dir)?;
    create_dir(&src_ui_dir)?;

    write_text(&root.join("forge.toml"), &apply(AI_LOCAL_FORGE_TOML))?;
    write_text(&root.join("Cargo.toml"), &apply(AI_LOCAL_CARGO_TOML))?;
    write_text(&root.join(".gitignore"), AI_LOCAL_GITIGNORE)?;
    write_text(&root.join("package.json"), &apply(AI_LOCAL_PACKAGE_JSON))?;
    write_text(&root.join("vite.config.ts"), AI_LOCAL_VITE_CONFIG)?;
    write_text(&root.join("tsconfig.json"), AI_LOCAL_TSCONFIG)?;
    write_text(&root.join("index.html"), &apply(AI_LOCAL_INDEX_HTML))?;
    write_text(&src_dir.join("main.rs"), AI_LOCAL_MAIN_RS)?;
    write_text(&src_ui_dir.join("forge.d.ts"), AI_LOCAL_FORGE_DTS)?;
    write_text(&src_ui_dir.join("main.tsx"), AI_LOCAL_MAIN_TSX)?;
    write_text(&src_ui_dir.join("App.tsx"), &apply(AI_LOCAL_APP_TSX))?;
    write_text(&src_ui_dir.join("style.css"), AI_LOCAL_STYLE_CSS)?;

    Ok(())
}

fn resolve_forge_dep_spec(explicit_path: Option<&Path>) -> String {
    if let Some(p) = explicit_path {
        let escaped = p.to_string_lossy().replace('\\', "/");
        return format!(
            r#"{{ package = "forge-app", path = "{escaped}", default-features = false }}"#
        );
    }

    let cli_manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Some(crates_dir) = cli_manifest_dir.parent() {
        let sibling_forge = crates_dir.join("forge");
        if sibling_forge.join("Cargo.toml").is_file() {
            let escaped = sibling_forge.to_string_lossy().replace('\\', "/");
            return format!(
                r#"{{ package = "forge-app", path = "{escaped}", default-features = false }}"#
            );
        }
    }

    format!(
        r#"{{ package = "forge-app", version = "{}", default-features = false }}"#,
        env!("CARGO_PKG_VERSION")
    )
}

fn sanitize_crate_name(raw: &str) -> Result<String> {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if ch == '-' || ch == '_' || ch == ' ' {
            if !out.ends_with('-') && !out.is_empty() {
                out.push('-');
            }
        } else {
            return Err(CliError::InvalidArgument(format!(
                "invalid character '{ch}' in project name '{raw}'"
            )));
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        return Err(CliError::InvalidArgument(format!(
            "project name '{raw}' must contain ASCII letters or digits"
        )));
    }
    if trimmed.as_bytes()[0].is_ascii_digit() {
        return Ok(format!("app-{trimmed}"));
    }
    Ok(trimmed)
}

fn humanize_title(crate_name: &str) -> String {
    crate_name
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn create_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| CliError::Io {
        path: path.to_path_buf(),
        message: format!("failed to create directory: {e}"),
    })
}

fn write_text(path: &Path, content: &str) -> Result<()> {
    fs::write(path, content).map_err(|e| CliError::Io {
        path: path.to_path_buf(),
        message: format!("failed to write file: {e}"),
    })
}
