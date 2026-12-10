use std::process::ExitCode;

use clap::Parser;
use forge_cli::bindings::{BindingsOptions, run_bindings};
use forge_cli::build::{BuildOptions, SigningOptions, run_build_signed};
use forge_cli::cef_provisioner::CachedCefProvisioner;
use forge_cli::dev::{DevOptions, OsProcessRunner, run_dev};
use forge_cli::doctor::{DoctorOptions, run_doctor};
use forge_cli::inspect::{InspectOptions, run_inspect};
use forge_cli::new::{NewOptions, create_project};
use forge_cli::permissions::{
    PermissionsExplainOptions, PermissionsInitOptions, run_permissions_explain,
    run_permissions_init,
};
use forge_cli::runtime_cmd::{RuntimeCmdOptions, inspect_runtime};
use forge_cli::schema_cmd::run_schema;
use forge_cli::signer::{
    KeygenOptions, MergeManifestsOptions, SignArtifactOptions, run_keygen, run_merge_manifests,
    run_sign_artifact,
};
use forge_cli::verify::{VerifyOptions, run_verify};
use forge_cli::{Cli, Commands, PermissionsAction, SignerAction};

fn main() -> ExitCode {
    let cli = Cli::parse();

    let outcome = match cli.command {
        Commands::New {
            path,
            template,
            runtime,
            ci,
            ai,
            forge_path,
        } => create_project(&NewOptions {
            target_dir: path,
            template,
            runtime,
            ci,
            ai,
            forge_path,
        })
        .map(|created| {
            println!(
                "Created FORGE project at {} (strategy: {})",
                created.display(),
                runtime.as_str()
            );
            if ci {
                println!(
                    "  Generated CI release workflow: {}",
                    created.join(".github/workflows/release.yml").display()
                );
            }
            if ai {
                println!(
                    "  Generated AI agent guide:      {}",
                    created.join("AGENTS.md").display()
                );
            }
            println!("Next steps:");
            println!("  cd {}", created.display());
            if template.uses_npm() {
                println!("  npm install");
            }
            println!("  cargo test");
            println!("  forge dev");
        }),
        Commands::Dev {
            manifest_path,
            runtime,
            release,
            no_watch,
            no_before_dev,
            app_args,
        } => {
            let provisioner = CachedCefProvisioner::default();
            let runner = OsProcessRunner;
            run_dev(
                &DevOptions {
                    manifest_path,
                    runtime_override: runtime,
                    release,
                    watch: !no_watch,
                    run_before_dev: !no_before_dev,
                    app_args,
                },
                &provisioner,
                &runner,
            )
        }
        Commands::Build {
            manifest_path,
            runtime,
            format,
            out_dir,
            updater_key,
            updater_base_url,
            release_notes,
            universal,
        } => {
            let provisioner = CachedCefProvisioner::default();
            let runner = OsProcessRunner;
            let mut signing = SigningOptions::from_env();
            if updater_key.is_some() {
                signing.updater_key_path = updater_key;
            }
            if updater_base_url.is_some() {
                signing.updater_base_url = updater_base_url;
            }
            if release_notes.is_some() {
                signing.release_notes = release_notes;
            }
            run_build_signed(
                &BuildOptions {
                    manifest_path,
                    runtime_override: runtime,
                    format,
                    out_dir,
                    universal,
                },
                &signing,
                &provisioner,
                &runner,
            )
            .map(|artifacts| {
                println!(
                    "Built standalone bundle: {} (runtime: {} — {} via {})",
                    artifacts.app_dir.display(),
                    artifacts.runtime_resolution.kind.as_str(),
                    artifacts.runtime_resolution.engine.display_name(),
                    artifacts.runtime_resolution.source.label()
                );
                println!("  Executable: {}", artifacts.binary_path.display());
                for (label, maybe_path) in [
                    ("Tarball:   ", &artifacts.tarball_path),
                    ("Debian pkg:", &artifacts.deb_path),
                    ("AppImage:  ", &artifacts.appimage_path),
                    ("NSIS setup:", &artifacts.nsis_path),
                    ("MSI setup: ", &artifacts.msi_path),
                    ("Zip:       ", &artifacts.zip_path),
                    ("macOS .app:", &artifacts.macos_app_path),
                    ("macOS .dmg:", &artifacts.dmg_path),
                    ("Updater:   ", &artifacts.latest_json_path),
                    ("Checksums: ", &artifacts.checksums_path),
                ] {
                    if let Some(p) = maybe_path {
                        println!("  {label} {}", p.display());
                    }
                }
            })
        }
        Commands::Signer { action } => match action {
            SignerAction::Keygen { out_path, force } => run_keygen(&KeygenOptions {
                out_key_path: out_path,
                force,
            })
            .map(|out| {
                println!("Generated Ed25519 updater keypair:");
                println!(
                    "  Private key (keep secret!): {}",
                    out.secret_key_path.display()
                );
                println!(
                    "  Public key:                 {}",
                    out.public_key_path.display()
                );
                println!(
                    "\nAdd to forge.toml:\n[updater]\npubkey = \"{}\"",
                    out.public_key_base64
                );
            }),
            SignerAction::Sign {
                file,
                key_path,
                version,
                url,
                platform,
            } => run_sign_artifact(&SignArtifactOptions {
                artifact_path: file,
                secret_key_path: key_path,
                version,
                platform,
                download_url: url,
            })
            .map(|out| {
                eprintln!(
                    "Wrote detached signature to {}",
                    out.sig_file_path.display()
                );
                let json = serde_json::to_string_pretty(&out.entry).unwrap_or_default();
                println!("{json}");
            }),
            SignerAction::Merge {
                manifests,
                out,
                notes,
                allow_overwrite,
            } => run_merge_manifests(&MergeManifestsOptions {
                input_manifests: manifests,
                out_path: out.clone(),
                notes_override: notes,
                allow_overwrite,
            })
            .map(|unified| {
                println!(
                    "Merged {} platform entries (v{}) into {}",
                    unified.platforms.len(),
                    unified.version,
                    out.display()
                );
            }),
        },
        Commands::Permissions { action } => match action {
            PermissionsAction::Init {
                manifest_path,
                runtime,
                presets,
                include_secrets,
            } => {
                let provisioner = CachedCefProvisioner::default();
                let runner = OsProcessRunner;
                run_permissions_init(
                    &PermissionsInitOptions {
                        manifest_path,
                        runtime_override: runtime,
                        presets: presets.into_iter().map(Into::into).collect(),
                        include_secrets,
                    },
                    &provisioner,
                    &runner,
                )
                .map(|allowed| {
                    println!(
                        "Updated [permissions] in forge.toml ({} explicit allow entries):",
                        allowed.len()
                    );
                    for entry in allowed {
                        println!("  - {entry}");
                    }
                })
            }
            PermissionsAction::Explain {
                manifest_path,
                runtime,
                window,
                json,
            } => {
                let provisioner = CachedCefProvisioner::default();
                let runner = OsProcessRunner;
                run_permissions_explain(
                    &PermissionsExplainOptions {
                        manifest_path,
                        runtime_override: runtime,
                        window,
                    },
                    &provisioner,
                    &runner,
                )
                .and_then(|report| {
                    if json {
                        println!("{}", report.render_json()?);
                    } else {
                        println!("{}", report.render_table());
                    }
                    Ok(())
                })
            }
        },
        Commands::Bindings {
            manifest_path,
            out_path,
            runtime,
        } => {
            let provisioner = CachedCefProvisioner::default();
            let runner = OsProcessRunner;
            run_bindings(
                &BindingsOptions {
                    manifest_path,
                    runtime_override: runtime,
                    out_path,
                },
                &provisioner,
                &runner,
            )
            .map(|written| {
                println!("Generated TypeScript bindings at {}", written.display());
            })
        }
        Commands::Doctor {
            manifest_path,
            runtime,
        } => {
            let runner = OsProcessRunner;
            let report = run_doctor(
                &DoctorOptions {
                    manifest_path,
                    runtime_filter: runtime,
                    cef_cache_dir_override: None,
                },
                &runner,
            );
            println!("{}", report.render());
            if report.is_healthy() {
                Ok(())
            } else {
                return ExitCode::FAILURE;
            }
        }
        Commands::Runtime {
            manifest_path,
            runtime,
            json,
            current,
        } => inspect_runtime(&RuntimeCmdOptions {
            manifest_path,
            runtime_override: runtime,
        })
        .and_then(|report| {
            if current {
                println!("{}", report.active.kind.as_str());
                Ok(())
            } else if json {
                println!("{}", report.render_json()?);
                Ok(())
            } else {
                println!("{}", report.render_table());
                Ok(())
            }
        }),
        Commands::Inspect {
            manifest_path,
            runtime,
            json,
            check,
        } => {
            let provisioner = CachedCefProvisioner::default();
            let runner = OsProcessRunner;
            run_inspect(
                &InspectOptions {
                    manifest_path,
                    runtime_override: runtime,
                    check_bindings: true,
                },
                &provisioner,
                &runner,
            )
            .and_then(|report| {
                if json {
                    println!("{}", report.render_json()?);
                } else {
                    println!("{}", report.render_summary());
                }
                if check && !report.is_clean() {
                    return Err(forge_cli::CliError::InvalidArgument(format!(
                        "inspection failed with {} issue(s)",
                        report.issues.len()
                    )));
                }
                Ok(())
            })
        }
        Commands::Verify {
            manifest_path,
            runtime,
            json,
            smoke,
            skip_bindings_check,
        } => {
            let provisioner = CachedCefProvisioner::default();
            let runner = OsProcessRunner;
            run_verify(
                &VerifyOptions {
                    manifest_path,
                    runtime_override: runtime,
                    check_bindings: !skip_bindings_check,
                    run_smoke: smoke,
                },
                &provisioner,
                &runner,
            )
            .and_then(|report| {
                if json {
                    println!("{}", report.render_json()?);
                } else {
                    println!("{}", report.render_summary());
                }
                if !report.passed {
                    return Err(forge_cli::CliError::InvalidArgument(
                        "verification failed (see steps above)".into(),
                    ));
                }
                Ok(())
            })
        }
        Commands::Schema { out } => run_schema(out.as_deref()).map(|json| {
            if let Some(path) = out {
                println!("Wrote FORGE manifest JSON Schema to {}", path.display());
                println!(
                    "Tip: add `#:schema ./{}` at the top of forge.toml for VS Code / Cursor / Zed autocomplete.",
                    path.display()
                );
            } else {
                println!("{json}");
            }
        }),
    };

    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
