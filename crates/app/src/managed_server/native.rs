use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use tokio::{fs, sync::watch};
use tokio_util::sync::CancellationToken;

use super::{Dotnet, Package, Stage, process, require_directory};

pub(super) async fn install(
    (package, support, dotnet): (Package, PathBuf, Option<&Path>),
    cancel: CancellationToken,
    progress: watch::Sender<Stage>,
) -> Result<PathBuf> {
    let (version, tool) = match package {
        Package::CSharp => ("0.28.0", "dotnet"),
        Package::Go => ("v0.20.0", "go"),
        Package::Rust => ("1.95.0", "rustup"),
        _ => bail!("Expected a native server package"),
    };
    ensure!(!cancel.is_cancelled(), "Installation cancelled");
    let root = super::package_root(&support, package).await?;
    // В прежнем каталоге версии мог остаться toolchain без rust-src.
    let release = if package == Package::Rust {
        root.join(format!("{version}-rust-src"))
    } else {
        root.join(version)
    };
    if fs::try_exists(&release).await? {
        progress.send_replace(Stage::Verify);
        return verify(package, &release).await;
    }
    let staging = tokio::task::spawn_blocking(move || tempfile::tempdir_in(root)).await??;
    let dir = staging.path();
    let output = dir.join("release");
    fs::create_dir(&output).await?;
    let sdk = if package == Package::CSharp {
        Some(Dotnet::detect(dotnet).await?)
    } else {
        None
    };
    let program = sdk
        .as_ref()
        .map_or_else(|| Path::new(tool), |sdk| sdk.path.as_path());
    let command = install_command((package, version), program, (dir, &output)).await?;
    ensure!(!cancel.is_cancelled(), "Installation cancelled");
    progress.send_replace(Stage::Download);
    process::run(command, dir, &cancel).await?;
    progress.send_replace(Stage::Install);
    if package == Package::Rust {
        let mut toolchains = fs::read_dir(dir.join("rustup/toolchains")).await?;
        let toolchain = toolchains
            .next_entry()
            .await?
            .context("rustup did not install a toolchain")?;
        fs::rename(toolchain.path(), output.join("toolchain")).await?;
    }
    progress.send_replace(Stage::Verify);
    verify(package, &output).await?;
    ensure!(!cancel.is_cancelled(), "Installation cancelled");
    if let Err(error) = fs::rename(&output, &release).await
        && !matches!(
            error.kind(),
            std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::DirectoryNotEmpty
        )
    {
        return Err(error.into());
    }
    verify(package, &release).await
}

async fn install_command(
    (package, version): (Package, &str),
    program: &Path,
    (dir, output): (&Path, &Path),
) -> Result<tokio::process::Command> {
    let mut command = process::isolated(program, dir, program.parent()).await?;
    match package {
        Package::CSharp => {
            // Выбранный хост сам выбирает SDK без ограничений из родительского global.json.
            fs::write(dir.join("global.json"), br#"{"sdk":{}}"#).await?;
            let config = dir.join("NuGet.Config");
            fs::write(&config, br#"<configuration><packageSources><clear/><add key="nuget.org" value="https://api.nuget.org/v3/index.json"/></packageSources></configuration>"#).await?;
            command
                .env("DOTNET_CLI_HOME", dir)
                .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
                .env("DOTNET_NOLOGO", "1")
                .args([
                    "tool",
                    "install",
                    package.name(),
                    "--version",
                    version,
                    "--tool-path",
                ])
                .arg(output)
                .arg("--configfile")
                .arg(config);
        }
        Package::Go => {
            command
                .env("GOBIN", output)
                .env("GOPATH", dir.join("go"))
                .arg("install")
                .arg(format!("golang.org/x/tools/gopls@{version}"));
        }
        Package::Rust => {
            command
                .env("RUSTUP_HOME", dir.join("rustup"))
                .env("CARGO_HOME", dir.join("cargo"))
                .args([
                    "toolchain",
                    "install",
                    version,
                    "--no-self-update",
                    "--profile",
                    "minimal",
                    "--component",
                    "rust-analyzer",
                    "--component",
                    "rust-src",
                ]);
        }
        _ => bail!("Expected a native server package"),
    }
    Ok(command)
}

async fn verify(package: Package, release: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    require_directory(release).await?;
    let bin = if package == Package::Rust {
        release.join("toolchain/bin")
    } else {
        release.to_owned()
    };
    let file = bin.join(package.executable());
    let metadata = fs::symlink_metadata(&file)
        .await
        .with_context(|| format!("Missing {}", file.display()))?;
    ensure!(
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0,
        "Not an executable: {}",
        file.display()
    );
    ensure!(
        fs::canonicalize(&file)
            .await?
            .starts_with(fs::canonicalize(release).await?),
        "Server is outside CodeView"
    );
    Ok(file)
}
