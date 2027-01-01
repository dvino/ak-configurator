//! Route keyboard calls to a same-user desktop session at discovery time.
//! The private preamble is consumed before any client-supplied JSON.
//! Once connected never replay requests against a standalone backend.
#[cfg(unix)]
#[path = "ipc/unix.rs"]
mod local;
#[cfg(windows)]
#[path = "ipc/windows.rs"]
mod local;

use super::{backend::Backend, strict_input, Adapter};
use crate::app::ak820_shared::Owner;
use rmcp::ServiceExt;
use std::{io, sync::Arc, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

const MAGIC: &[u8; 8] = b"AKMCP01\0";
const DEADLINE: Duration = Duration::from_secs(3);

async fn handshake<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S) -> io::Result<(bool, bool)> {
    let mut header = [0; 9];
    stream.read_exact(&mut header).await?;
    if &header[..8] != MAGIC || header[8] > 3 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    stream.write_all(&header).await?;
    Ok((header[8] & 1 != 0, header[8] & 2 != 0))
}

async fn serve<S>(mut stream: S, owner: Owner) -> anyhow::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (control, expose) = timeout(DEADLINE, handshake(&mut stream)).await??;
    let backend = Backend::create(false, control, expose, Some(owner));
    let shutdown = backend.clone();
    let (reader, writer) = tokio::io::split(stream);
    let result = async move {
        let transport = strict_input::transport(reader, writer);
        Adapter {
            backend,
            router: None,
        }
        .serve(transport)
        .await?
        .waiting()
        .await?;
        Ok::<(), anyhow::Error>(())
    }
    .await;
    tokio::task::spawn_blocking(move || shutdown.shutdown()).await?;
    result
}

pub(crate) fn start(owner: Owner) {
    let _ = std::thread::Builder::new()
        .name("ak820-mcp-owner".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(async move {
                let Ok(mut listener) = local::Listener::bind().await else {
                    return;
                };
                let slots = Arc::new(tokio::sync::Semaphore::new(4));
                loop {
                    match listener.accept().await {
                        Ok(peer) => {
                            let Ok(slot) = slots.clone().try_acquire_owned() else {
                                continue;
                            };
                            let owner = owner.clone();
                            tokio::spawn(async move {
                                let _slot = slot;
                                let _ = serve(peer, owner).await;
                            });
                        }
                        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => continue,
                        Err(_) => break,
                    }
                }
            });
        });
}

type Session = rmcp::service::RunningService<rmcp::RoleClient, ()>;

async fn connect(control: bool, expose: bool) -> anyhow::Result<Option<Session>> {
    let mut stream = match timeout(DEADLINE, local::connect()).await? {
        Ok(stream) => stream,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None)
        }
        Err(e) => return Err(e.into()),
    };
    let mut header = [0; 9];
    header[..8].copy_from_slice(MAGIC);
    header[8] = u8::from(control) | (u8::from(expose) << 1);
    stream.write_all(&header).await?;
    let mut response = [0; 9];
    timeout(DEADLINE, stream.read_exact(&mut response)).await??;
    anyhow::ensure!(response == header, "Incompatible MCP session");
    let (reader, writer) = tokio::io::split(stream);
    let transport =
        rmcp::transport::async_rw::AsyncRwTransport::<rmcp::RoleClient, _, _>::new(reader, writer)
            .with_max_line_length(2 * 1024 * 1024);
    Ok(Some(timeout(DEADLINE, ().serve(transport)).await??))
}

pub(super) fn device_tool(name: &str, session: bool) -> bool {
    matches!(
        name,
        "ak820_devices"
            | "ak820_session"
            | "ak820_read"
            | "ak820_keyboard"
            | "ak820_trace"
            | "ak820_tests"
            | "ak820_update"
            | "ak820_restore"
            | "ak820_reset"
            | "ak820_operation"
    ) || name == "ak820_backup" && session
}

enum Link {
    Standalone,
    Connected(Arc<Session>),
    Lost,
}

pub(super) struct Router {
    control: bool,
    expose: bool,
    link: tokio::sync::Mutex<Link>,
}

impl Router {
    pub fn new(control: bool, expose: bool) -> Self {
        Self {
            control,
            expose,
            link: tokio::sync::Mutex::new(Link::Standalone),
        }
    }

    pub async fn session(&self) -> Option<Arc<Session>> {
        match &*self.link.lock().await {
            Link::Connected(session) => Some(session.clone()),
            _ => None,
        }
    }

    async fn route(&self, backend: &Backend, discover: bool) -> Result<Option<Arc<Session>>, ()> {
        let mut link = self.link.lock().await;
        if let Link::Connected(session) = &*link {
            if !session.is_closed() {
                return Ok(Some(session.clone()));
            }
            *link = Link::Lost;
        }
        // Never switch owners in the middle of a stand-alone session, or
        // submit an uncertain operation to another backend after disconnect.
        if discover && backend.can_attach() {
            *link = match connect(self.control, self.expose).await {
                Ok(Some(session)) => Link::Connected(Arc::new(session)),
                Ok(None) => Link::Standalone,
                Err(_) => Link::Lost,
            };
        }
        match &*link {
            Link::Standalone => Ok(None),
            Link::Connected(session) => Ok(Some(session.clone())),
            Link::Lost => Err(()),
        }
    }

    pub async fn call(
        &self,
        backend: &Backend,
        request: rmcp::model::CallToolRequestParams,
    ) -> serde_json::Value {
        let name = request.name;
        let mut args = request.arguments.unwrap_or_default();
        let scoped = device_tool(&name, args.contains_key("device_session_id"))
            && !(name == "ak820_operation"
                && backend.owns_operation(args.get("operation_id").and_then(|v| v.as_str())));
        if scoped {
            let session = match self.route(backend, name == "ak820_devices").await {
                Err(()) => return backend.disconnected(),
                Ok(session) => session,
            };
            if let Some(session) = session {
                if name == "ak820_keyboard" {
                    if let Err(error) = backend.prepare_shared(&mut args).await {
                        return error;
                    }
                }
                let call = rmcp::model::CallToolRequestParams::new(name).with_arguments(args);
                match session.call_tool(call).await {
                    Ok(reply) => {
                        return reply
                            .structured_content
                            .unwrap_or_else(|| backend.disconnected())
                    }
                    Err(_) => {
                        let mut link = self.link.lock().await;
                        if matches!(&*link, Link::Connected(current) if Arc::ptr_eq(current, &session))
                        {
                            *link = Link::Lost;
                        }
                        return backend.disconnected();
                    }
                }
            }
        }
        backend.call(&name, serde_json::Value::Object(args)).await
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use tests::run_peer;

// A standalone owner can step aside for the desktop between operations.
// This endpoint accepts only the current physical instance's fingerprint.
// It cannot send a keyboard command, choose a target or change permissions.
fn endpoint(device: &crate::device::Device) -> Option<(String, [u8; 32])> {
    use sha2::{Digest, Sha256};
    if !device.is_ak820() || device.path.is_empty() || device.instance_token.is_empty() {
        return None;
    }
    let mut hash = Sha256::new();
    hash.update(b"AK820 desktop handoff v1");
    for field in [&device.path, &device.instance_token, &device.serial_number] {
        hash.update((field.len() as u64).to_le_bytes());
        hash.update(field.as_bytes());
    }
    let id = hash.finalize();
    Some((format!("idle-{:.16}", format!("{id:x}")), id.into()))
}

pub(super) async fn handoff_server<F, Fut>(
    target: crate::device::Device,
    mut stop: tokio::sync::oneshot::Receiver<()>,
    release: F,
) where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let Some((name, id)) = endpoint(&target) else {
        return;
    };
    let Ok(mut listener) = local::Listener::bind_named(&name).await else {
        return;
    };
    loop {
        let mut peer = tokio::select! {
            _ = &mut stop => break,
            accepted = listener.accept() => match accepted {
                Ok(peer) => peer,
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => continue,
                Err(_) => break,
            }
        };
        let mut request = [0; 32];
        if !matches!(
            timeout(Duration::from_secs(1), peer.read_exact(&mut request)).await,
            Ok(Ok(_))
        ) || request != id
        {
            continue;
        }
        let released = timeout(DEADLINE, release()).await.unwrap_or(false);
        let _ = peer.write_u8(u8::from(released)).await;
        if released {
            break;
        }
    }
}

#[cfg(not(test))]
pub(crate) fn claim_idle(target: &crate::device::Device) -> bool {
    if crate::isolated_runtime() || tokio::runtime::Handle::try_current().is_ok() {
        return false;
    }
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return false;
    };
    runtime
        .block_on(async { matches!(timeout(DEADLINE, request_idle(target)).await, Ok(Ok(true))) })
}

async fn request_idle(target: &crate::device::Device) -> io::Result<bool> {
    let (name, id) = endpoint(target).ok_or(io::ErrorKind::InvalidInput)?;
    let mut peer = local::connect_named(&name).await?;
    peer.write_all(&id).await?;
    Ok(peer.read_u8().await? == 1)
}
