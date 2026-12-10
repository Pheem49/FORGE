use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use serde::Serialize;

use crate::cef_provisioner::CefProvisioner;
use crate::dev::{
    CommandSpec, ProcessRunner, load_manifest, resolve_cargo_feature_args, resolve_runtime,
};
use crate::inspect::{InspectOptions, InspectReport, run_inspect};
use crate::{CliError, Result, RuntimeChoice};

#[derive(Debug, Clone)]
pub struct VerifyOptions {
    pub manifest_path: Option<PathBuf>,
    pub runtime_override: Option<RuntimeChoice>,
    pub check_bindings: bool,
    pub run_smoke: bool,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self {
            manifest_path: None,
            runtime_override: None,
            check_bindings: true,
            run_smoke: false,
        }
    }
}

/// Outcome of a single verification stage inside [`VerifyReport`].
#[derive(Debug, Clone, Serialize)]
pub struct VerifyStepResult {
    pub name: String,
    pub passed: bool,
    pub duration_ms: u64,
    pub detail: String,
}

/// End-to-end deterministic verification summary produced by `forge verify`.
#[derive(Debug, Clone, Serialize)]
pub struct VerifyReport {
    pub passed: bool,
    pub total_duration_ms: u64,
    pub steps: Vec<VerifyStepResult>,
    pub inspect: Option<InspectReport>,
}

impl VerifyReport {
    pub fn render_summary(&self) -> String {
        let mut lines = Vec::new();
        lines.push("FORGE Verification Summary".to_string());
        lines.push("==========================".to_string());
        for step in &self.steps {
            let icon = if step.passed { "✔" } else { "✖" };
            lines.push(format!(
                "  {icon} {:<24} ({:>5} ms) {}",
                step.name, step.duration_ms, step.detail
            ));
        }
        lines.push(format!(
            "\nResult: {} in {} ms",
            if self.passed { "PASSED" } else { "FAILED" },
            self.total_duration_ms
        ));
        lines.join("\n")
    }

    pub fn render_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|e| {
            CliError::InvalidArgument(format!("failed to serialize verify report: {e}"))
        })
    }
}

/// Executes the single-command AI-agent & CI verification loop:
/// 1. Static capability & bindings audit (`forge inspect --check`)
/// 2. Headless Rust test suite (`cargo test`)
/// 3. Optional live native window smoke round-trip (`FORGE_SMOKE_TEST=1`)
pub fn run_verify<P, R>(opts: &VerifyOptions, provisioner: &P, runner: &R) -> Result<VerifyReport>
where
    P: CefProvisioner,
    R: ProcessRunner,
{
    let total_start = Instant::now();
    let (_manifest_file, project_root, parsed) = load_manifest(opts.manifest_path.as_deref())?;
    let active_runtime = resolve_runtime(&parsed, opts.runtime_override);
    let mut steps = Vec::new();

    // Step 1: Permission coverage & TypeScript bindings drift audit
    let inspect_start = Instant::now();
    let inspect_res = run_inspect(
        &InspectOptions {
            manifest_path: opts.manifest_path.clone(),
            runtime_override: opts.runtime_override,
            check_bindings: opts.check_bindings,
        },
        provisioner,
        runner,
    );
    let inspect_ms = elapsed_ms(&inspect_start);
    let inspect_report = match inspect_res {
        Ok(report) => {
            let clean = report.is_clean();
            let detail = if clean {
                format!(
                    "{} commands audited, bindings {:?}",
                    report.command_count, report.bindings_status
                )
            } else {
                report.issues.join("; ")
            };
            steps.push(VerifyStepResult {
                name: "inspect (audit)".to_string(),
                passed: clean,
                duration_ms: inspect_ms,
                detail,
            });
            Some(report)
        }
        Err(err) => {
            steps.push(VerifyStepResult {
                name: "inspect (audit)".to_string(),
                passed: false,
                duration_ms: inspect_ms,
                detail: err.to_string(),
            });
            None
        }
    };

    // Step 2: Sub-ms headless `cargo test`
    let test_start = Instant::now();
    let cargo_toml = project_root.join("Cargo.toml");
    let mut test_args = vec!["test".to_string()];
    if cargo_toml.is_file() {
        let feature_args = resolve_cargo_feature_args(&cargo_toml, active_runtime)?;
        test_args.extend(feature_args);
    }
    let test_spec = CommandSpec {
        program: "cargo".to_string(),
        args: test_args,
        current_dir: project_root.clone(),
        env: BTreeMap::new(),
    };
    let test_code = runner.run(&test_spec)?;
    steps.push(VerifyStepResult {
        name: "cargo test (headless)".to_string(),
        passed: test_code == 0,
        duration_ms: elapsed_ms(&test_start),
        detail: if test_code == 0 {
            "all headless & unit tests passed".to_string()
        } else {
            format!("cargo test exited with code {test_code}")
        },
    });

    // Step 3 (Optional): Live native window + IPC/Range/Stream parity smoke test
    if opts.run_smoke {
        let smoke_start = Instant::now();
        let mut env = BTreeMap::new();
        env.insert("FORGE_SMOKE_TEST".to_string(), "1".to_string());
        env.insert(
            "FORGE_RUNTIME".to_string(),
            active_runtime.as_str().to_string(),
        );
        env.insert(
            "FORGE_MANIFEST_DIR".to_string(),
            project_root.to_string_lossy().into_owned(),
        );
        if active_runtime == RuntimeChoice::Cef {
            let cef_dir =
                provisioner.ensure_cef_ready_for_version(parsed.runtime.cef.version.as_deref())?;
            let cef_str = cef_dir.to_string_lossy().into_owned();
            env.insert("CEF_PATH".to_string(), cef_str.clone());
            crate::dev::inject_library_search_path(&mut env, &cef_str);
        }
        let mut run_args = vec!["run".to_string()];
        if cargo_toml.is_file() {
            run_args.extend(resolve_cargo_feature_args(&cargo_toml, active_runtime)?);
        }
        let smoke_spec = CommandSpec {
            program: "cargo".to_string(),
            args: run_args,
            current_dir: project_root,
            env,
        };
        let smoke_code = runner.run(&smoke_spec)?;
        steps.push(VerifyStepResult {
            name: format!("live smoke ({})", active_runtime.as_str()),
            passed: smoke_code == 0,
            duration_ms: elapsed_ms(&smoke_start),
            detail: if smoke_code == 0 {
                "real window + Range 206 + streaming IPC verified".to_string()
            } else {
                format!("live smoke test exited with code {smoke_code}")
            },
        });
    }

    let passed = steps.iter().all(|s| s.passed);
    Ok(VerifyReport {
        passed,
        total_duration_ms: elapsed_ms(&total_start),
        steps,
        inspect: inspect_report,
    })
}

fn elapsed_ms(started: &Instant) -> u64 {
    started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
}
