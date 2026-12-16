use std::path::PathBuf;

use anyhow::Result;

use super::client::Verified;

#[cfg(not(target_os = "macos"))]
pub(super) fn replace(_package: Verified) -> Result<PathBuf> {
    anyhow::bail!("Для этой платформы нет установщика")
}

#[cfg(target_os = "macos")]
pub(super) fn replace(package: Verified) -> Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let current = mac::bundle(&exe)?;
    let (archive, version) = package.into_parts();
    mac::replace_bundle(current, archive, &version)?;
    Ok(current.to_owned())
}

#[cfg(target_os = "macos")]
mod mac {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::process::Command;

    use anyhow::{Context as _, Result, ensure};
    use flate2::read::GzDecoder;
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use semver::Version;

    pub(super) fn replace_bundle(
        current: &Path,
        archive: impl Read,
        version: &Version,
    ) -> Result<()> {
        let parent = current.parent().context("Нет родительского каталога")?;
        let staging = tempfile::Builder::new()
            .prefix(".codeview-")
            .tempdir_in(parent)?;
        extract(archive, staging.path())?;
        let candidate = staging.path().join("CodeView.app");
        validate(&candidate, version)?;
        // Не заменяем пакет, если другой экземпляр уже установил новую версию.
        validate(current, &super::super::client::CURRENT.parse()?)?;
        renameat_with(CWD, &candidate, CWD, current, RenameFlags::EXCHANGE)?;
        Ok(())
    }

    pub(super) fn bundle(exe: &Path) -> Result<&Path> {
        let bundle = exe.ancestors().nth(3).context("Нет пакета приложения")?;
        ensure!(bundle.ends_with("CodeView.app"));
        ensure!(exe == bundle.join("Contents/MacOS/CodeView"));
        Ok(bundle)
    }

    fn extract(archive: impl Read, directory: &Path) -> Result<()> {
        let mut tar = tar::Archive::new(GzDecoder::new(archive));
        let mut remaining = 2_u64 * 1024 * 1024 * 1024;
        for (index, entry) in tar.entries()?.enumerate() {
            let mut entry = entry?;
            ensure!(index < 16_384);
            let kind = entry.header().entry_type();
            ensure!(kind.is_file() || kind.is_dir());
            ensure!(entry.path()?.starts_with("CodeView.app"));
            remaining = remaining
                .checked_sub(entry.size())
                .context("Архив слишком большой")?;
            ensure!(entry.unpack_in(directory)?);
        }
        Ok(())
    }

    fn property(app: &Path, field: &str) -> Result<String> {
        let output = Command::new("/usr/bin/plutil")
            .args(["-extract", field, "raw", "-o", "-"])
            .arg(app.join("Contents/Info.plist"))
            .output()?;
        ensure!(output.status.success());
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    }

    fn validate(app: &Path, version: &Version) -> Result<()> {
        ensure!(property(app, "CFBundleIdentifier")? == "dev.codeview.app");
        ensure!(property(app, "CFBundleExecutable")? == "CodeView");
        let short = format!("{}.{}.{}", version.major, version.minor, version.patch);
        ensure!(property(app, "CFBundleShortVersionString")? == short);
        let exe = app.join("Contents/MacOS/CodeView");
        ensure!(exe.is_file() && exe.metadata()?.permissions().mode() & 0o111 != 0);
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            arch => arch,
        };
        ensure!(
            Command::new("/usr/bin/lipo")
                .arg(exe)
                .args(["-verify_arch", arch])
                .status()?
                .success()
        );
        ensure!(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict", "--deep"])
                .arg(app)
                .status()?
                .success()
        );
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use flate2::{Compression, write::GzEncoder};

        fn fixture(dir: &Path, version: &str, binary: &Path) -> Result<std::path::PathBuf> {
            let app = dir.join("CodeView.app");
            let contents = app.join("Contents");
            std::fs::create_dir_all(contents.join("MacOS"))?;
            std::fs::copy(binary, contents.join("MacOS/CodeView"))?;
            std::fs::write(
                contents.join("Info.plist"),
                format!(
                    r#"
                <plist version="1.0"><dict>
                <key>CFBundleExecutable</key><string>CodeView</string>
                <key>CFBundleIdentifier</key><string>dev.codeview.app</string>
                <key>CFBundlePackageType</key><string>APPL</string>
                <key>CFBundleShortVersionString</key><string>{version}</string>
                </dict></plist>"#
                ),
            )?;
            // Подписываем ad hoc только пустую тестовую программу.
            ensure!(
                Command::new("/usr/bin/codesign")
                    .args(["--force", "--sign", "-"])
                    .arg(&app)
                    .status()?
                    .success()
            );
            Ok(app)
        }

        #[test]
        fn update_exchanges_temporary_bundles_only_after_validation() -> Result<()> {
            // Arrange: пустой бинарник той же архитектуры, что и приложение.
            let dir = tempfile::tempdir()?;
            let source = dir.path().join("fixture.rs");
            let binary = dir.path().join("fixture");
            std::fs::write(&source, "fn main() {}")?;
            ensure!(
                Command::new("rustc")
                    .arg(source)
                    .arg("-o")
                    .arg(&binary)
                    .status()?
                    .success()
            );
            let current = env!("CARGO_PKG_VERSION");
            let installed = fixture(dir.path(), current, &binary)?;
            let incoming = fixture(&dir.path().join("incoming"), "2.0.0", &binary)?;
            let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
            tar.append_dir_all("CodeView.app", incoming)?;
            let archive = tar.into_inner()?.finish()?;
            let field = "CFBundleShortVersionString";

            // Act: несоответствие версии не меняет установленный пакет.
            assert!(
                replace_bundle(&installed, archive.as_slice(), &Version::new(3, 0, 0)).is_err()
            );
            assert_eq!(property(&installed, field)?, current);
            replace_bundle(&installed, archive.as_slice(), &Version::new(2, 0, 0))?;

            // Assert: тот же путь открывает новый пакет с целой подписью.
            assert_eq!(property(&installed, field)?, "2.0.0");
            validate(&installed, &Version::new(2, 0, 0))?;
            Ok(())
        }

        #[test]
        fn loose_binaries_are_not_install_targets() {
            assert!(bundle(Path::new("/tmp/target/debug/codeview")).is_err());
            assert!(bundle(Path::new("/tmp/Foo.app/Contents/MacOS/CodeView")).is_err());
            assert!(bundle(Path::new("/tmp/CodeView.app/Contents/MacOS/CodeView")).is_ok());
        }

        #[test]
        fn rejects_a_bundle_link_to_an_external_directory() -> Result<()> {
            // Arrange: архив содержит ссылку вместо каталога с ресурсами.
            let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            tar.append_link(&mut header, "CodeView.app/Contents", "/tmp")?;
            let bytes = tar.into_inner()?.finish()?;
            let dir = tempfile::tempdir()?;
            // Act: пробуем распаковать пакет во временный каталог.
            let result = extract(bytes.as_slice(), dir.path());
            // Assert: ссылка не попадает на диск.
            assert!(result.is_err());
            assert!(!dir.path().join("CodeView.app").exists());
            Ok(())
        }
    }
}
