use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use forge::manifest::{ExportedCommand, Manifest, NamedTsType};
use forge_cli::Result;
use forge_cli::bindings::{BindingsOptions, render_typescript_bindings, run_bindings};
use forge_cli::cef_provisioner::CefProvisioner;
use forge_cli::dev::{CommandSpec, ProcessRunner};

struct DummyCef(PathBuf);
impl CefProvisioner for DummyCef {
    fn ensure_cef_ready(&self) -> Result<PathBuf> {
        Ok(self.0.clone())
    }
}

struct ExportMockRunner {
    exported: Vec<ExportedCommand>,
    calls: RefCell<Vec<CommandSpec>>,
}

impl ProcessRunner for ExportMockRunner {
    fn run(&self, spec: &CommandSpec) -> Result<i32> {
        self.calls.borrow_mut().push(spec.clone());
        if let Some((_, export_file)) = spec
            .env
            .iter()
            .find(|(k, _)| k.as_str() == "FORGE_EXPORT_COMMANDS")
        {
            let json = serde_json::to_string_pretty(&self.exported).unwrap();
            fs::write(export_file, json).unwrap();
        }
        Ok(0)
    }
}

#[test]
fn render_typescript_bindings_emits_interfaces_enums_command_map_and_event_types() {
    let commands = vec![
        ExportedCommand {
            name: "notes.search".into(),
            builtin: false,
            payload_ts: Some("SearchReq".into()),
            result_ts: Some("SearchReply".into()),
            stream_item_ts: None,
            types: vec![
                NamedTsType {
                    name: "SearchReq".into(),
                    declaration: "export interface SearchReq {\n  query: string;\n  limit?: number | null;\n}".into(),
                },
                NamedTsType {
                    name: "SortMode".into(),
                    declaration: "export type SortMode = \"recent\" | \"title\";".into(),
                },
                NamedTsType {
                    name: "SearchReply".into(),
                    declaration: "export interface SearchReply {\n  items: string[];\n  sort: SortMode;\n}".into(),
                },
            ],
        },
        ExportedCommand {
            name: "vault.get".into(),
            builtin: false,
            payload_ts: Some("VaultKeyReq".into()),
            result_ts: Some("string | null".into()),
            stream_item_ts: None,
            types: vec![NamedTsType {
                name: "VaultKeyReq".into(),
                declaration: "export interface VaultKeyReq {\n  key: string;\n}".into(),
            }],
        },
        ExportedCommand {
            name: "vault.delete".into(),
            builtin: false,
            payload_ts: Some("VaultKeyReq".into()),
            result_ts: Some("boolean".into()),
            stream_item_ts: None,
            // Duplicate `VaultKeyReq` across commands must be deduplicated cleanly!
            types: vec![NamedTsType {
                name: "VaultKeyReq".into(),
                declaration: "export interface VaultKeyReq {\n  key: string;\n}".into(),
            }],
        },
        ExportedCommand {
            name: "window.close".into(),
            builtin: true,
            payload_ts: Some("void".into()),
            result_ts: Some("void".into()),
            stream_item_ts: None,
            types: vec![],
        },
        ExportedCommand {
            name: "legacy.untyped".into(),
            builtin: false,
            payload_ts: None,
            result_ts: None,
            stream_item_ts: None,
            types: vec![],
        },
        ExportedCommand {
            name: "chat.stream".into(),
            builtin: false,
            payload_ts: Some("SearchReq".into()),
            result_ts: Some("number".into()),
            stream_item_ts: Some("TokenChunk".into()),
            types: vec![NamedTsType {
                name: "TokenChunk".into(),
                declaration: "export interface TokenChunk {\n  text: string;\n}".into(),
            }],
        },
    ];

    let dts = render_typescript_bindings(&commands);

    // 1. Union contains both typed and untyped commands
    assert!(dts.contains("| \"legacy.untyped\""));
    assert!(dts.contains("| \"notes.search\""));
    assert!(dts.contains("| \"vault.get\""));
    assert!(dts.contains("convertFileSrc(filePath: string): string;"));
    assert!(dts.contains("declare module \"@forge-app/api\""));

    // 2. Named TypeScript interfaces & string-literal unions are emitted and deduplicated
    assert!(
        dts.contains("export interface SearchReq {\n  query: string;\n  limit?: number | null;\n}")
    );
    assert!(dts.contains("export type SortMode = \"recent\" | \"title\";"));
    assert_eq!(dts.matches("export interface VaultKeyReq").count(), 1);

    // 3. ForgeCommandTypes maps every typed command accurately
    assert!(dts.contains("\"notes.search\": { payload: SearchReq; result: SearchReply };"));
    assert!(dts.contains("\"vault.get\": { payload: VaultKeyReq; result: string | null };"));
    assert!(dts.contains("\"vault.delete\": { payload: VaultKeyReq; result: boolean };"));
    assert!(dts.contains("\"window.close\": { payload: void; result: void };"));
    assert!(!dts.contains("\"legacy.untyped\": { payload:"));

    // 4. Built-in native OS file drop & desktop lifecycle events are typed in ForgeEventTypes
    assert!(dts.contains("\"window:file-hover\": { paths: string[] };"));
    assert!(dts.contains("\"window:file-drop\": { paths: string[] };"));
    assert!(dts.contains("\"window:file-hover-cancelled\": null;"));
    assert!(dts.contains("\"window:theme-changed\": { label: string; theme: ForgeTheme };"));
    assert!(dts.contains("\"context-menu:click\": { id: string };"));
    assert!(dts.contains("\"app:before-quit\": null;"));
    assert!(dts.contains("export interface ForgeScreenBridge"));

    // 5. Streaming commands emit ForgeStreamTypes + TokenChunk interface
    assert!(dts.contains("export interface TokenChunk {\n  text: string;\n}"));
    assert!(
        dts.contains("\"chat.stream\": { payload: SearchReq; item: TokenChunk; result: number };")
    );
}

#[test]
fn run_bindings_writes_typed_dts_and_manifest_parses_shell_commands() {
    let temp = tempfile::tempdir().unwrap();
    let ui_dir = temp.path().join("src-ui");
    fs::create_dir_all(&ui_dir).unwrap();

    let manifest_toml = r#"
[app]
name = "typed-demo"
version = "0.5.0"
identifier = "dev.forge.typed"
assets = "src-ui"

[[shell.commands]]
name = "ffmpeg-probe"
program = "ffprobe"
args = ["-v", "quiet", "-print_format", "json", "${arg}"]
sidecar = true
allow_flags = false
"#;
    let manifest_path = temp.path().join("forge.toml");
    fs::write(&manifest_path, manifest_toml).unwrap();
    fs::write(
        temp.path().join("Cargo.toml"),
        "[package]\nname = \"typed-demo\"\nversion = \"0.5.0\"\nedition = \"2024\"\n",
    )
    .unwrap();

    // Verify shared Manifest parses `[shell.commands]`
    let parsed = Manifest::parse(manifest_toml).unwrap();
    assert_eq!(parsed.shell.commands.len(), 1);
    assert_eq!(parsed.shell.commands[0].name, "ffmpeg-probe");
    assert!(parsed.shell.commands[0].sidecar);
    assert!(!parsed.shell.commands[0].allow_flags);

    let runner = ExportMockRunner {
        exported: vec![ExportedCommand {
            name: "shell.execute".into(),
            builtin: false,
            payload_ts: Some("ShellInvokeReq".into()),
            result_ts: Some("ShellOutput".into()),
            stream_item_ts: None,
            types: vec![
                NamedTsType {
                    name: "ShellInvokeReq".into(),
                    declaration: "export interface ShellInvokeReq {\n  name: string;\n  args?: string[];\n}".into(),
                },
                NamedTsType {
                    name: "ShellOutput".into(),
                    declaration: "export interface ShellOutput {\n  code: number;\n  stdout: string;\n  stderr: string;\n}".into(),
                },
            ],
        }],
        calls: RefCell::new(Vec::new()),
    };

    let out = run_bindings(
        &BindingsOptions {
            manifest_path: Some(manifest_path),
            runtime_override: None,
            out_path: None,
        },
        &DummyCef(temp.path().to_path_buf()),
        &runner,
    )
    .unwrap();

    assert_eq!(
        fs::canonicalize(&out).unwrap(),
        fs::canonicalize(ui_dir.join("forge-commands.d.ts")).unwrap()
    );
    let written = fs::read_to_string(&out).unwrap();
    assert!(written.contains("export interface ShellInvokeReq"));
    assert!(written.contains("export interface ShellOutput"));
    assert!(
        written.contains("\"shell.execute\": { payload: ShellInvokeReq; result: ShellOutput };")
    );
}
