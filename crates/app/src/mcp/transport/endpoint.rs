use std::{
    fs::{self, Metadata, Permissions},
    io,
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

use tokio::net::UnixListener;

pub(super) fn validate(socket: &Path) -> io::Result<()> {
    let directory = socket
        .parent()
        .ok_or_else(|| io::Error::other("Не указан каталог сокета MCP"))?;
    check_directory(&directory.symlink_metadata()?)?;
    if !socket.symlink_metadata()?.file_type().is_socket() {
        return Err(io::Error::other("Путь не указывает на Unix-сокет MCP"));
    }
    Ok(())
}

fn check_directory(directory: &Metadata) -> io::Result<()> {
    if !directory.is_dir() || directory.mode() & 0o777 != 0o700 {
        return Err(io::Error::other("Недопустимые права каталога MCP"));
    }
    Ok(())
}

#[derive(Debug)]
pub(super) struct Endpoint {
    directory: PathBuf,
    directory_identity: Metadata,
    socket: PathBuf,
    socket_identity: Option<Metadata>,
}

impl Endpoint {
    pub(super) fn bind() -> io::Result<(Self, UnixListener)> {
        // На macOS TMPDIR может превышать предел длины пути Unix-сокета.
        let base = Path::new("/tmp").canonicalize()?;
        let temporary = tempfile::Builder::new()
            .prefix("codeview-")
            .rand_bytes(16)
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(base)?;
        let directory_identity = temporary.path().symlink_metadata()?;
        check_directory(&directory_identity)?;
        let mut endpoint = Self {
            socket: temporary.path().join("mcp.sock"),
            // Не удаляем каталог рекурсивно: в нём могут появиться чужие файлы.
            directory: temporary.keep(),
            directory_identity,
            socket_identity: None,
        };
        let listener = UnixListener::bind(&endpoint.socket)?;
        endpoint.socket_identity = Some(endpoint.socket.symlink_metadata()?);
        Ok((endpoint, listener))
    }

    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }

    fn cleanup(&self) -> io::Result<()> {
        let directory = self.directory.symlink_metadata()?;
        if !directory.is_dir() || !same_file(&directory, &self.directory_identity) {
            return Ok(());
        }
        if let Some(original) = &self.socket_identity {
            remove_socket(&self.socket, original)?;
        }
        fs::remove_dir(&self.directory)
    }
}

fn remove_socket(socket: &Path, original: &Metadata) -> io::Result<()> {
    match socket.symlink_metadata() {
        Ok(current) if current.file_type().is_socket() && same_file(&current, original) => {
            fs::remove_file(socket)
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn same_file(current: &Metadata, original: &Metadata) -> bool {
    current.dev() == original.dev() && current.ino() == original.ino()
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if let Err(error) = self.cleanup() {
            tracing::warn!(%error, "Не удалось очистить каталог сокета MCP");
        }
    }
}
