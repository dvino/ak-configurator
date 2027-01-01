use std::io::{self, ErrorKind};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Security::{EqualSid, GetTokenInformation, TokenElevation, TokenUser, TOKEN_QUERY, TOKEN_USER},
    Storage::FileSystem::SECURITY_IDENTIFICATION,
    System::{
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
};

pub(super) type Client = NamedPipeClient;
pub(super) type Peer = NamedPipeServer;
pub(super) struct Listener(NamedPipeServer, String);

fn name() -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let profile = dirs::config_dir().ok_or(ErrorKind::NotFound)?;
    let id = Sha256::digest(profile.as_os_str().as_encoded_bytes());
    Ok(format!(r"\\.\pipe\ak820-mcp-v1-{id:x}"))
}

fn identity(process: HANDLE) -> io::Result<(Vec<usize>, u32)> {
    let mut raw = std::ptr::null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut raw) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    // Aligned storage for TOKEN_USER and the inline SID it points into.
    let mut user = vec![0usize; 128];
    let mut size = 0;
    let mut elevated = 0u32;
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            user.as_mut_ptr().cast(),
            std::mem::size_of_val(user.as_slice()) as u32,
            &mut size,
        ) == 0
            || GetTokenInformation(
                token.as_raw_handle(),
                TokenElevation,
                (&mut elevated as *mut u32).cast(),
                4,
                &mut size,
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok((user, elevated))
}

fn verify(pipe: HANDLE, server: bool) -> io::Result<()> {
    let mut pid = 0;
    unsafe {
        let found = if server {
            GetNamedPipeServerProcessId(pipe, &mut pid)
        } else {
            GetNamedPipeClientProcessId(pipe, &mut pid)
        };
        if found == 0 {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if raw.is_null() {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let process = OwnedHandle::from_raw_handle(raw);
        let (peer, level) = identity(process.as_raw_handle())?;
        let (own, current) = identity(GetCurrentProcess())?;
        if level != current
            || EqualSid(
                (*peer.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                (*own.as_ptr().cast::<TOKEN_USER>()).User.Sid,
            ) == 0
        {
            return Err(ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

pub(super) async fn connect() -> io::Result<Client> {
    connect_named("desktop").await
}

pub(super) async fn connect_named(suffix: &str) -> io::Result<Client> {
    let client = ClientOptions::new()
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(format!("{}-{suffix}", name()?))?;
    verify(client.as_raw_handle(), true)?;
    Ok(client)
}

fn create(path: &str, first: bool) -> io::Result<Peer> {
    ServerOptions::new()
        .first_pipe_instance(first)
        .reject_remote_clients(true)
        .create(path)
}

impl Listener {
    pub(super) async fn bind() -> io::Result<Self> {
        Self::bind_named("desktop").await
    }

    pub(super) async fn bind_named(suffix: &str) -> io::Result<Self> {
        let path = format!("{}-{suffix}", name()?);
        Ok(Self(create(&path, true)?, path))
    }

    pub(super) async fn accept(&mut self) -> io::Result<Peer> {
        self.0.connect().await?;
        let connected = std::mem::replace(&mut self.0, create(&self.1, false)?);
        verify(connected.as_raw_handle(), false)?;
        Ok(connected)
    }
}
