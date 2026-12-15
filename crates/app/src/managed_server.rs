use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use sha2::{Digest as _, Sha512};
use tokio::fs;
use tokio::io::AsyncReadExt as _;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

#[cfg(unix)]
mod npm;
#[cfg(all(test, unix))]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Package {
    Pyright,
    Basedpyright,
}

impl Package {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Pyright => "pyright",
            Self::Basedpyright => "basedpyright",
        }
    }

    pub(crate) const fn executable(self) -> &'static str {
        match self {
            Self::Pyright => "pyright-langserver",
            Self::Basedpyright => "basedpyright-langserver",
        }
    }

    // dist.integrity из https://registry.npmjs.org/<имя>/<версия>, SHA-512 в hex.
    const fn release(self) -> (&'static str, &'static str) {
        match self {
            Self::Pyright => (
                "1.1.407",
                concat!(
                    "cd4fa979314455476890d432501846418b7e35623fdda88d96f05b0c14ac9f94",
                    "e2df7e17125154b3e1838d0cc26dc8587e44fe0ef3004f73a431c5780ae11f0e"
                ),
            ),
            Self::Basedpyright => (
                "1.31.4",
                concat!(
                    "5c43a79eda517b3342e2d8fee9c6574ff672ed07314d9a31dadaf5d48eccbc81",
                    "4751072e3cd5332f20b13f678d8ee3ed05ac34d42eba09e19a3633929cf38548"
                ),
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Stage {
    Download,
    Install,
    Verify,
}

pub(crate) async fn install(
    target: (Package, PathBuf),
    cancel: CancellationToken,
    progress: watch::Sender<Stage>,
) -> Result<PathBuf> {
    let (_, sha512) = target.0.release();
    let installer = Installer {
        npm: Path::new("npm"),
        sha512,
        cancel,
        progress,
    };
    installer.run(target).await
}

struct Installer<'a> {
    npm: &'a Path,
    sha512: &'static str,
    cancel: CancellationToken,
    progress: watch::Sender<Stage>,
}

impl Installer<'_> {
    fn check_cancelled(&self) -> Result<()> {
        ensure!(!self.cancel.is_cancelled(), "Установка отменена");
        Ok(())
    }

    async fn run(&self, (package, support): (Package, PathBuf)) -> Result<PathBuf> {
        self.check_cancelled()?;
        ensure!(
            support.is_absolute(),
            "Нужен абсолютный путь к данным CodeView"
        );
        let name = package.name();
        let (version, _) = package.release();
        let servers = support.join("servers");
        let root = servers.join(name);
        for directory in [&servers, &root] {
            fs::create_dir_all(directory).await?;
            require_directory(directory).await?;
        }
        let release = root.join(version);
        if fs::try_exists(&release).await? {
            self.progress.send_replace(Stage::Verify);
            return verify(package, &release).await;
        }

        let staging = tokio::task::spawn_blocking(move || tempfile::tempdir_in(root)).await??;
        let result = self.prepare(package, staging.path()).await;
        if let Err(error) = tokio::task::spawn_blocking(move || staging.close()).await? {
            tracing::warn!(%error, "Не удалось удалить временный каталог npm");
        }
        result
    }

    async fn prepare(&self, package: Package, staging: &Path) -> Result<PathBuf> {
        let name = package.name();
        let (version, _) = package.release();
        let archive = format!("{name}-{version}.tgz");
        let url = format!("https://registry.npmjs.org/{name}/-/{archive}");
        self.progress.send_replace(Stage::Download);
        fs::write(staging.join("package.json"), br#"{"private":true}"#).await?;
        self.npm(staging, &["pack", &url])
            .await
            .context("Ошибка загрузки из npm")?;
        tokio::select! {
            () = self.cancel.cancelled() => anyhow::bail!("Установка отменена"),
            result = check_archive(staging.join(&archive), self.sha512) => result?,
        }

        self.progress.send_replace(Stage::Install);
        let local = format!("./{archive}");
        self.npm(
            staging,
            &[
                "install",
                "--offline",
                "--omit=optional",
                "--no-save",
                &local,
            ],
        )
        .await
        .context("Ошибка установки пакета npm")?;

        self.progress.send_replace(Stage::Verify);
        let modules = staging.join("node_modules");
        verify(package, &modules).await?;
        self.check_cancelled()?;
        // Параллельная установка другого проекта может первой опубликовать эту версию.
        let release = staging.with_file_name(version);
        match fs::rename(modules, &release).await {
            Ok(()) => {}
            Err(error) => match error.kind() {
                std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::DirectoryNotEmpty => {}
                _ => return Err(error.into()),
            },
        }
        verify(package, &release).await
    }

    #[cfg(not(unix))]
    async fn npm(&self, _: &Path, _: &[&str]) -> Result<()> {
        anyhow::bail!("Установка через npm поддерживается только в Unix")
    }
}

async fn check_archive(path: PathBuf, expected: &str) -> Result<()> {
    let mut file = fs::File::open(path).await?;
    let mut digest = Sha512::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).await?;
        if count == 0 {
            break;
        }
        digest.update(buffer.split_at(count).0);
    }
    ensure!(
        format!("{:x}", digest.finalize()) == expected,
        "SHA-512 архива npm не совпадает"
    );
    Ok(())
}

async fn require_directory(path: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(path).await?.is_dir(),
        "Ожидался каталог без символической ссылки: {}",
        path.display()
    );
    Ok(())
}

async fn verify(package: Package, modules: &Path) -> Result<PathBuf> {
    require_directory(modules).await?;
    let executable = modules.join(".bin").join(package.executable());
    let entry = fs::canonicalize(&executable)
        .await
        .context("Не найден исполняемый файл сервера")?;
    let expected = fs::canonicalize(modules)
        .await?
        .join(package.name())
        .join("langserver.index.js");
    ensure!(entry == expected, "Ссылка указывает за пределы пакета npm");
    let metadata = fs::metadata(entry).await?;
    ensure!(metadata.is_file(), "Путь сервера не указывает на файл");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        ensure!(
            metadata.permissions().mode() & 0o111 != 0,
            "Нет права на запуск сервера"
        );
    }
    Ok(executable)
}
