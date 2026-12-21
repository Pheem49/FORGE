# Releasing FORGE (`forge-app-derive`, `forge-app` & `forge-app-cli`)

FORGE ships as three coordinated crates from a single workspace:
1. **`forge-app-derive`** (`[lib] name = "forge_derive"`) — Optional `#[derive(TsSchema)]` procedural macro crate.
2. **`forge-app`** (`[lib] name = "forge"`) — Core runtime, multi-window kernel, permission gate, and native plugins.
3. **`forge-app-cli`** (`[[bin]] name = "forge"`) — Project scaffolder, live dev runner, doctor, signer, bindings generator, and cross-OS bundler.

---

## 1. Pre-Release Verification Checklist

Run the full local suite and dry-run packaging checks before tagging a release:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --features forge-app/plugins,forge-app/desktop-ui,forge-app/derive -- -D warnings
cargo test --workspace --features forge-app/plugins,forge-app/desktop-ui,forge-app/derive
cargo check -p forge-app --features webview,cef,cef/dox,plugins,dev-tools,desktop-ui,derive

# Verify live window & IPC smoke tests on both engines:
FORGE_SMOKE_TEST=1 cargo run -p forge-app-cli -- dev --manifest-path examples/hello-forge/forge.toml --runtime webview
FORGE_SMOKE_TEST=1 cargo run -p forge-app-cli -- dev --manifest-path examples/hello-forge/forge.toml --runtime cef

# Verify crates.io tarballs:
cargo publish --dry-run -p forge-app-derive
cargo package -p forge-app --no-verify
cargo package -p forge-app-cli --no-verify
```

---

## 2. Publishing Order on crates.io

Publish in dependency order (**`forge-app-derive` → `forge-app` → `forge-app-cli`**):

```bash
cargo publish -p forge-app-derive
cargo publish -p forge-app
cargo publish -p forge-app-cli
```

Once published, anyone can install the `forge` CLI globally via:

```bash
cargo install forge-app-cli
```

---

## 3. Tagging & GitHub Release Automation

Pushing a version tag (`v1.2.0`) triggers [`.github/workflows/release.yml`](../.github/workflows/release.yml), which:
1. Runs `cargo publish --dry-run -p forge-app-derive` and `cargo package --list` for `forge-app` and `forge-app-cli`.
2. Builds prebuilt `forge` CLI binaries (`forge-cli-linux-x86_64.tar.gz`, `forge-cli-macos-aarch64.tar.gz`, `forge-cli-windows-x86_64.zip`) natively across `ubuntu-24.04`, `windows-latest`, and `macos-latest`, while also running `forge build` on `examples/hello-forge` to verify the cross-OS bundler in CI.
3. Merges and verifies all per-OS CLI checksums into a single unified `SHA256SUMS` file and attaches the CLI archives and `SHA256SUMS` to the GitHub Release in one atomic job.

```bash
git tag -a v0.4.0 -m "FORGE v0.4.0 — Production Desktop Parity & Trusted Distribution"
git push origin main --tags
```
