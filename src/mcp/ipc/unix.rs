use std::io::{self, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::PathBuf;
use tokio::net::{UnixListener, UnixStream};

pub(super) type Client = UnixStream;
pub(super) type Peer = UnixStream;
pub(super) struct Listener(UnixListener, PathBuf);

fn path(create: bool) -> io::Result<PathBuf> {
    let dir = dirs::runtime_dir()
        .or_else(dirs::config_dir)
        .ok_or(ErrorKind::NotFound)?
        .join("ak820-mcp");
    if create {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
    }
    let metadata = dir.symlink_metadata()?;
    if !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(dir.join("desktop-v1.sock"))
}

fn verify(stream: UnixStream) -> io::Result<UnixStream> {
    if stream.peer_cred()?.uid() != unsafe { libc::geteuid() } {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(stream)
}

pub(super) async fn connect() -> io::Result<Client> {
    connect_named("desktop-v1.sock").await
}

pub(super) async fn connect_named(name: &str) -> io::Result<Client> {
    verify(UnixStream::connect(path(false)?.with_file_name(name)).await?)
}

impl Listener {
    pub(super) async fn bind() -> io::Result<Self> {
        Self::bind_named("desktop-v1.sock").await
    }

    pub(super) async fn bind_named(name: &str) -> io::Result<Self> {
        Self::bind_at(path(true)?.with_file_name(name)).await
    }

    pub(super) async fn bind_at(path: PathBuf) -> io::Result<Self> {
        if let Ok(metadata) = path.symlink_metadata() {
            if !metadata.file_type().is_socket() || metadata.uid() != unsafe { libc::geteuid() } {
                return Err(ErrorKind::PermissionDenied.into());
            }
            match UnixStream::connect(&path).await {
                Err(e) if e.kind() == ErrorKind::ConnectionRefused => std::fs::remove_file(&path)?,
                _ => return Err(ErrorKind::AddrInUse.into()),
            }
        }
        let listener = UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Self(listener, path))
    }

    pub(super) async fn accept(&mut self) -> io::Result<Peer> {
        verify(self.0.accept().await?.0)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.1);
    }
}
