//! `khaos-motion-mcp.exe`: the MCP server an AI client starts (stdio, one JSON-RPC message per
//! line). It answers initialize / tools/list itself and passes tools/call to the running Khaos
//! Motion over 127.0.0.1, starting the app next to it if none is open (Vault: 74 - MCP (AI control)).
use km_core::mcp;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

type Conn = (BufReader<TcpStream>, TcpStream);

/// `--phone`: the phone app over USB (adb). `--phone <address> --code <code>`: over Wi-Fi, with
/// the address and code from the phone's Settings › AI tools.
#[derive(Clone)]
struct Phone {
    addr: Option<String>,
    code: Option<String>,
}

fn phone_arg() -> Option<Phone> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let i = args.iter().position(|a| a == "--phone")?;
    let addr = args.get(i + 1).filter(|a| !a.starts_with("--")).cloned();
    let code = args.iter().position(|a| a == "--code").and_then(|j| args.get(j + 1)).cloned();
    Some(Phone { addr, code })
}

const PHONE_PORT: u16 = 47820;
const PHONE_FILE: &str = "/sdcard/Android/data/com.khaosclip.khaosmotion/files/mcp.json";

/// adb from PATH or the usual Android SDK folders.
fn adb() -> std::process::Command {
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    let sdk = ["ANDROID_HOME", "ANDROID_SDK_ROOT"].iter().filter_map(std::env::var_os).map(std::path::PathBuf::from)
        .chain(std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("Android").join("Sdk")))
        .chain(std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|d| std::path::PathBuf::from(d).join("Android").join("Sdk")))
        .map(|d| d.join("platform-tools").join(exe))
        .find(|p| p.exists());
    let mut c = std::process::Command::new(sdk.unwrap_or_else(|| exe.into()));
    c.stdin(std::process::Stdio::null());
    c
}

fn connect_phone(p: &Phone) -> Result<Conn, String> {
    let (host, token) = match &p.addr {
        Some(a) => (a.clone(), p.code.clone().ok_or("over Wi-Fi give --code (Settings › AI tools on the phone)")?),
        None => {
            let fwd = adb().args(["forward", &format!("tcp:{PHONE_PORT}"), &format!("tcp:{PHONE_PORT}")]).output()
                .map_err(|e| format!("adb isn't installed or not found ({e})"))?;
            if !fwd.status.success() {
                return Err(format!("adb: {} (is the phone plugged in with USB debugging on?)", String::from_utf8_lossy(&fwd.stderr).trim()));
            }
            let cat = adb().args(["shell", "cat", PHONE_FILE]).output().map_err(|e| e.to_string())?;
            let ep: mcp::Endpoint = serde_json::from_slice(&cat.stdout).map_err(|_| "open Khaos Motion on the phone first".to_string())?;
            ("127.0.0.1".into(), p.code.clone().unwrap_or(ep.token))
        }
    };
    let host = if host.contains(':') { host } else { format!("{host}:{PHONE_PORT}") };
    let addr: SocketAddr = host.parse().map_err(|e| format!("bad address {host}: {e}"))?;
    let mut w = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("the phone didn't answer at {addr} ({e}); is Khaos Motion open, with AI tools on?"))?;
    w.set_read_timeout(Some(Duration::from_secs(90))).ok();
    writeln!(w, "{}", json!({ "token": token })).map_err(|e| e.to_string())?;
    Ok((BufReader::new(w.try_clone().map_err(|e| e.to_string())?), w))
}

fn connect() -> Result<Conn, String> {
    let text = std::fs::read_to_string(mcp::endpoint_path())
        .map_err(|_| "Khaos Motion isn't running".to_string())?;
    let ep: mcp::Endpoint = serde_json::from_str(&text)
        .map_err(|e| format!("bad {}: {e}", mcp::endpoint_path().display()))?;
    let addr = SocketAddr::from(([127, 0, 0, 1], ep.port));
    let mut w = TcpStream::connect_timeout(&addr, Duration::from_secs(1))
        .map_err(|e| format!("Khaos Motion didn't answer ({e})"))?;
    // a render or a long export setup can take a while; the app gives up on its side at 60 s
    w.set_read_timeout(Some(Duration::from_secs(90))).ok();
    writeln!(w, "{}", json!({ "token": ep.token })).map_err(|e| e.to_string())?;
    Ok((BufReader::new(w.try_clone().map_err(|e| e.to_string())?), w))
}

/// Connect, or start the app (the exe beside this one) and wait for it.
fn connect_or_launch() -> Result<Conn, String> {
    if let Ok(c) = connect() {
        return Ok(c);
    }
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(if cfg!(windows) {
            "khaos-motion.exe"
        } else {
            "khaos-motion"
        });
    use std::process::{Command, Stdio};
    // not our pipes: the client must see this relay's stdout close when it exits
    let mut cmd = Command::new(&exe);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    cmd.spawn().map_err(|e| {
        format!(
            "Khaos Motion isn't running and couldn't be started from {} ({e})",
            exe.display()
        )
    })?;
    let until = Instant::now() + Duration::from_secs(40);
    loop {
        std::thread::sleep(Duration::from_millis(300));
        match connect() {
            Ok(c) => return Ok(c),
            Err(e) if Instant::now() > until => {
                return Err(format!("started Khaos Motion but it didn't answer: {e}"));
            }
            Err(_) => {}
        }
    }
}

fn tool_error(text: String) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

fn call(conn: &mut Option<Conn>, phone: &Option<Phone>, params: &Value) -> Value {
    let req = json!({ "name": params["name"], "arguments": params.get("arguments").cloned().unwrap_or(json!({})) });
    // a closed app (or a new window) drops the connection: reconnect once
    for _ in 0..2 {
        if conn.is_none() {
            let c = match phone {
                Some(p) => connect_phone(p),
                None => connect_or_launch(),
            };
            match c {
                Ok(c) => *conn = Some(c),
                Err(e) => return tool_error(e),
            }
        }
        let (r, w) = conn.as_mut().expect("connected");
        let mut line = String::new();
        let ok = writeln!(w, "{req}").is_ok() && r.read_line(&mut line).is_ok_and(|n| n > 0);
        if ok {
            return serde_json::from_str(&line)
                .unwrap_or_else(|e| tool_error(format!("bad answer from the app: {e}")));
        }
        *conn = None;
    }
    tool_error("lost the connection to Khaos Motion".into())
}

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    let mut conn: Option<Conn> = None;
    let phone = phone_arg();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(
                    out,
                    "{}",
                    json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": e.to_string() } })
                );
                let _ = out.flush();
                continue;
            }
        };
        // notifications (no id) need no answer
        let Some(id) = msg.get("id").cloned() else {
            continue;
        };
        let reply = match msg["method"].as_str().unwrap_or("") {
            "initialize" => {
                json!({ "jsonrpc": "2.0", "id": id, "result": mcp::initialize_result(msg["params"]["protocolVersion"].as_str()) })
            }
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" => {
                let mut tools = mcp::tools();
                if phone.is_some()
                    && let (Some(list), Some(extra)) = (tools.as_array_mut(), mcp::phone_tools().as_array())
                {
                    list.extend(extra.iter().cloned());
                }
                json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": tools } })
            }
            "tools/call" => {
                json!({ "jsonrpc": "2.0", "id": id, "result": call(&mut conn, &phone, &msg["params"]) })
            }
            m => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("method not found: {m}") } })
            }
        };
        if writeln!(out, "{reply}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
}
