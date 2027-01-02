use super::*;
use serde_json::{json, Value};
use std::process::Command;
use tokio::io::{AsyncBufReadExt, BufReader};

const CHILD: &str = "AK820_ISOLATED_PEER";
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

pub(crate) fn run_peer(owner: Owner, control: bool) {
    let dir = tempfile::tempdir().unwrap();
    let socket_dir = dir.path().join("ak820-mcp");
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&socket_dir)
        .unwrap();
    runtime().block_on(async {
        let sync = tokio::net::UnixListener::bind(dir.path().join("sync")).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "mcp::ipc::tests::isolated_peer", "--nocapture"])
            .env(CHILD, if control { "control" } else { "read" })
            .env("XDG_RUNTIME_DIR", dir.path())
            .spawn()
            .unwrap();
        let result = timeout(Duration::from_secs(15), async {
            // The client has already initialized MCP and created a local draft.
            let (mut signal, _) = sync.accept().await.unwrap();
            let mut listener = local::Listener::bind_at(socket_dir.join("desktop-v1.sock"))
                .await
                .unwrap();
            signal.write_u8(1).await.unwrap();
            let stream = listener.accept().await.unwrap();
            let socket = stream.into_std().unwrap();
            let closer = socket.try_clone().unwrap();
            let server = tokio::spawn(serve(
                tokio::net::UnixStream::from_std(socket).unwrap(),
                owner.clone(),
            ));
            assert_eq!(signal.read_u8().await.unwrap(), 2);
            // Simulate the editor connection disappearing. No MCP close.
            closer.shutdown(std::net::Shutdown::Both).unwrap();
            drop(listener);
            server.await.unwrap().unwrap();
            let mut listener = local::Listener::bind_at(socket_dir.join("desktop-v1.sock"))
                .await
                .unwrap();
            signal.write_u8(3).await.unwrap();
            serve(listener.accept().await.unwrap(), owner).await
        })
        .await;
        if result.is_err() {
            let _ = child.kill();
        }
        assert!(child.wait().unwrap().success());
        result.unwrap().unwrap();
    });
}

#[test]
fn isolated_peer() {
    let Ok(access) = std::env::var(CHILD) else {
        return;
    };
    let control = access == "control";
    runtime().block_on(async {
        let target = crate::device::Device {
            vendor_id: crate::ak820::VID, product_id: crate::ak820::PID,
            name: "model".into(), manufacturer: String::new(), serial_number: String::new(),
            bus_type: "USB".into(), path: "model".into(), instance_token: "offline".into(),
            firmware: crate::firmware::FirmwareProtocol::Vial,
        };
        let (_stop, rx) = tokio::sync::oneshot::channel();
        let idle = std::sync::atomic::AtomicBool::new(false);
        let server = handoff_server(target.clone(), rx, || async { idle.load(std::sync::atomic::Ordering::Acquire) });
        let client = async {
            let mut wrong = target.clone();
            wrong.instance_token.push('2');
            assert!(request_idle(&wrong).await.is_err());
            assert!(!request_idle(&target).await.unwrap());
            idle.store(true,std::sync::atomic::Ordering::Release);
            assert!(request_idle(&target).await.unwrap());
        };
        tokio::join!(biased; server, client);
        let mut cli = None;
        let connection = if std::env::var("AK820_TEST_SHARED_CLI").as_deref() == Ok("1") {
            use std::{os::fd::OwnedFd, os::unix::net::UnixStream};
            let (client, server) = UnixStream::pair().unwrap();
            client.set_nonblocking(true).unwrap();
            let mut command = Command::new("/app");
            command.arg("--mcp-stdio");
            if control {
                command.args(["--mcp-access=control","--mcp-expose-bindings"]);
            }
            cli = Some(command.stdin(OwnedFd::from(server.try_clone().unwrap()))
                .stdout(OwnedFd::from(server)).spawn().unwrap());
            tokio::net::UnixStream::from_std(client).unwrap()
        } else {
            let (client, server) = tokio::net::UnixStream::pair().unwrap();
            let backend = Backend::with_access(false, control, control);
            let shutdown = backend.clone();
            tokio::spawn(async move {
                let (reader, writer) = server.into_split();
                let transport = strict_input::transport(reader,writer);
                let router = Some(Arc::new(Router::new(control,control)));
                Adapter {backend,router}.serve(transport).await.unwrap().waiting().await.unwrap();
                shutdown.shutdown();
            });
            client
        };
        let mut io = BufReader::new(connection);
        let mut id = 0;
        macro_rules! send {
            ($message:expr) => {{
                let message = $message.to_string() + "\n";
                io.get_mut().write_all(message.as_bytes()).await.unwrap();
            }};
        }
        macro_rules! call {
            ($method:expr, $args:expr) => {{
                id += 1;
                send!(json!({"jsonrpc":"2.0","id":id,"method":$method,"params":$args}));
                let mut line = String::new();
                io.read_line(&mut line).await.unwrap();
                let reply: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(reply["id"],id);
                assert!(reply["error"].is_null(),"{reply}");
                reply["result"].clone()
            }};
        }
        macro_rules! tool {
            ($name:expr, $params:expr) => {{
                call!("tools/call",json!({"name":$name,"arguments":$params}))["structuredContent"].clone()
            }};
        }
        macro_rules! finish {
            ($op:expr) => { finish!($op, "completed") };
            ($op:expr, $state:expr) => {{
                let op = $op;
                assert_eq!(op["status"],"accepted","{op}");
                loop {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    let result = tool!("ak820_operation",json!({"action":"status","operation_id":op["data"]["operation_id"]}));
                    if result["data"]["state"] != "running" {
                        assert_eq!(result["data"]["state"],$state,"{result}");
                        break result["data"]["result"].clone();
                    }
                }
            }};
        }
        let _ = call!("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"offline","version":"1"}}));
        send!(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        let draft = tool!("ak820_project", json!({"action":"new","revision":0}));
        assert_eq!(draft["data"]["revision"], 1, "{draft}");
        let mut signal = tokio::net::UnixStream::connect(dirs::runtime_dir().unwrap().join("sync")).await.unwrap();
        assert_eq!(signal.read_u8().await.unwrap(), 1);
        let list = tool!("ak820_devices",json!({}));
        let device = &list["data"]["devices"][0]["device_id"];
        assert!(device.is_string(), "{list}");
        let session = finish!(tool!("ak820_session",json!({"action":"open","load":"full","device_id":device})));
        assert_eq!(session["data"]["shared"],true);
        let sid = &session["device_session_id"];
        // A non-live preset and no app rules deliberately cannot satisfy
        // these grants. The desktop loan must reject playback even before
        // input validation. The same calls must reach validation once idle.
        let layered = |session: &Value, applications| json!({
            "device_session_id":session["device_session_id"],
            "session_generation":session["session_generation"],
            "command":{"action":"play","revision":1,"duration_ms":100,
                       "source":{"kind":"layered","applications":applications,"openrgb_port":6742}}
        });
        if control {
            let scene = tool!("ak820_lighting",json!({"action":"set_preset","revision":0,"preset":"sunset"}));
            assert_eq!(scene["data"]["revision"],1,"{scene}");
            let frame = |rev| json!({"device_session_id":sid,"session_generation":session["session_generation"],
                "command":{"action":"show_frame","revision":rev,"elapsed_ms":500}});
            let old = tool!("ak820_keyboard",frame(0));
            assert_eq!(old["error"]["code"], "INVALID_LIGHTING","{old}");
            let valid = tool!("ak820_keyboard",frame(1));
            assert_eq!(finish!(valid,"failed")["error"]["code"],"DEVICE_BUSY");
            for apps in [false, true] {
                let rejected = tool!("ak820_keyboard",layered(&session, apps));
                let error = finish!(rejected,"failed");
                assert_eq!(error["error"]["code"],"DEVICE_BUSY","{error}");
            }
            let stale = tool!("ak820_keyboard",json!({"device_session_id":sid,"session_generation":session["session_generation"],
                "command":{"action":"apply","edit":{"kind":"key","layer":0,"row":0,"column":0,"binding":9}}}));
            assert_eq!(finish!(stale, "failed")["error"]["code"], "EDIT_CONFLICT");
        }
        let read = tool!("ak820_read",json!({"device_session_id":sid,"section":"layout","include_values":true,"layer":0}));
        let apply = tool!("ak820_keyboard",json!({"device_session_id":sid,"session_generation":session["session_generation"],
            "command":{"action":"apply","edit":{"kind":"key","layer":0,"row":0,"column":0,"binding":7}}}));
        if control {
            assert_eq!(read["status"],"ok","{read}");
            let keys = read["data"]["value"]["keys"].as_array().unwrap();
            let changed = keys.iter().find(|k| k["row"] == 0 && k["column"] == 0).unwrap();
            assert_eq!(changed["binding"], 8);
            assert_eq!(finish!(apply)["data"]["readback"],"verified");
        } else {
            assert_eq!(read["error"]["code"],"authorization_denied");
            assert_eq!(apply["error"]["code"],"authorization_denied");
        }
        signal.write_u8(2).await.unwrap();
        assert_eq!(signal.read_u8().await.unwrap(), 3);
        let stale = tool!("ak820_read",json!({"device_session_id":sid,"section":"layout"}));
        assert_eq!(stale["error"]["code"], "SESSION_STALE","{stale}");
        let list = tool!("ak820_devices",json!({"refresh":true}));
        let device = &list["data"]["devices"][0]["device_id"];
        assert!(device.is_string(), "{list}");
        let reopened = finish!(tool!("ak820_session",json!({"action":"open","load":"full","device_id":device})));
        let new_id = &reopened["device_session_id"];
        assert_ne!(sid,new_id);
        let stale = tool!("ak820_read",json!({"device_session_id":sid,"section":"layout"}));
        assert_eq!(stale["error"]["code"], "SESSION_STALE");
        let draft = tool!("ak820_project",json!({"action":"status"}));
        assert_eq!(draft["data"]["revision"],1, "{draft}");
        if control {
            for apps in [false, true] {
                let rejected = tool!("ak820_keyboard",layered(&reopened, apps));
                let error = finish!(rejected,"failed");
                assert_eq!(error["error"]["code"],"INVALID_LIGHTING","{error}");
            }
            let play = tool!("ak820_keyboard",json!({"device_session_id":new_id,"session_generation":reopened["session_generation"],
                "command":{"action":"play","revision":1,"duration_ms":350,"source":{"kind":"scene"}}}));
            let played = finish!(play);
            assert!(played["data"]["frames"].as_u64().unwrap() >= 2,"{played}");
            let read = tool!("ak820_read",json!({"device_session_id":new_id,"section":"rgb"}));
            assert_eq!(read["status"],"ok","{read}");
            let restore = tool!("ak820_keyboard",json!({"device_session_id":new_id,"session_generation":reopened["session_generation"],
                "command":{"action":"restore_effect"}}));
            assert_eq!(finish!(restore)["data"]["restored"],true);
            let mixed = tool!("ak820_lighting",json!({"action":"set_preset","revision":1,"preset":"studio"}));
            assert_eq!(mixed["data"]["revision"], 2, "{mixed}");
            let demo = tool!("ak820_keyboard",json!({"device_session_id":new_id,"session_generation":reopened["session_generation"],
                "command":{"action":"show_frame","revision":2,"elapsed_ms":500}}));
            assert_eq!(demo["error"]["code"], "INVALID_LIGHTING", "{demo}");
        }
        assert_eq!(tool!("ak820_session",json!({"action":"close","device_session_id":new_id}))["status"],"ok");
        drop(io);
        if let Some(mut cli) = cli {
            assert!(cli.wait().unwrap().success());
        }
    });
}
