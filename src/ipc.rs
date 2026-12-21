use std::fs;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::engine::{EngineCommand, EngineCommandSender};
use crate::source::{TorrentSource, parse_source};

const MAX_PATHS: usize = 64;
const MAX_PATH_LEN: usize = 32767;
const ACK: u8 = 0x01;
const HELLO_MAGIC: [u8; 8] = *b"RLIPC001";
const HELLO_ACK: [u8; 8] = *b"RLIPCACK";
const TOKEN_LEN: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Endpoint {
    port: u16,
    token: [u8; TOKEN_LEN],
}

pub struct IpcServer {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    port_file: PathBuf,
}

impl IpcServer {
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        let _ = fs::remove_file(&self.port_file);
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn port_file(data_dir: &Path) -> PathBuf {
    data_dir.join("ipc.port")
}

fn new_token() -> [u8; TOKEN_LEN] {
    let mut token = [0u8; TOKEN_LEN];
    if getrandom::fill(&mut token).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seed = format!("{}:{nanos}:{:p}", std::process::id(), &token);
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(seed.as_bytes());
        token.copy_from_slice(&digest[..TOKEN_LEN]);
    }
    token
}

fn encode_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn decode_hex(text: &str) -> Option<[u8; TOKEN_LEN]> {
    if text.len() != TOKEN_LEN * 2 {
        return None;
    }
    let mut out = [0u8; TOKEN_LEN];
    for (i, out_byte) in out.iter_mut().enumerate() {
        *out_byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn read_endpoint(data_dir: &Path) -> Option<Endpoint> {
    let text = fs::read_to_string(port_file(data_dir)).ok()?;
    let mut lines = text.lines();
    let port = lines.next()?.trim().parse::<u16>().ok()?;
    let token = decode_hex(lines.next()?.trim())?;
    Some(Endpoint { port, token })
}

fn write_endpoint(file: &Path, endpoint: &Endpoint) -> Result<()> {
    fs::write(
        file,
        format!("{}\n{}", endpoint.port, encode_hex(&endpoint.token)),
    )
    .with_context(|| format!("не удалось записать {}", file.display()))
}

fn read_u32(stream: &mut TcpStream) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    stream.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn client_handshake(stream: &mut TcpStream, token: &[u8; TOKEN_LEN]) -> io::Result<()> {
    let mut hello = Vec::with_capacity(HELLO_MAGIC.len() + TOKEN_LEN);
    hello.extend_from_slice(&HELLO_MAGIC);
    hello.extend_from_slice(token);
    stream.write_all(&hello)?;
    stream.flush()?;
    let mut ack = [0u8; 8];
    stream.read_exact(&mut ack)?;
    if ack != HELLO_ACK {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad hello ack"));
    }
    Ok(())
}

fn server_handshake(stream: &mut TcpStream, token: &[u8; TOKEN_LEN]) -> bool {
    let mut hello = [0u8; 8 + TOKEN_LEN];
    if stream.read_exact(&mut hello).is_err() {
        return false;
    }
    if hello[..8] != HELLO_MAGIC || hello[8..] != token[..] {
        return false;
    }
    stream.write_all(&HELLO_ACK).is_ok() && stream.flush().is_ok()
}

fn handle_client(mut stream: TcpStream, token: &[u8; TOKEN_LEN], sender: &EngineCommandSender) {
    // On Windows accepted sockets inherit the listener's non-blocking mode.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    if !server_handshake(&mut stream, token) {
        return;
    }
    let count = match read_u32(&mut stream) {
        Ok(count) if count as usize <= MAX_PATHS => count as usize,
        _ => return,
    };
    let mut paths = Vec::new();
    let mut magnets = Vec::new();
    for _ in 0..count {
        let len = match read_u32(&mut stream) {
            Ok(len) if len as usize <= MAX_PATH_LEN => len as usize,
            _ => return,
        };
        let mut bytes = vec![0u8; len];
        if stream.read_exact(&mut bytes).is_err() {
            return;
        }
        match String::from_utf8(bytes) {
            Ok(text) => match parse_source(&text) {
                Some(TorrentSource::File(path)) => paths.push(path),
                Some(TorrentSource::Magnet(uri)) => magnets.push(uri),
                None => {}
            },
            Err(_) => return,
        }
    }
    if !paths.is_empty() {
        let _ = sender.send(EngineCommand::AddPaths(paths));
    }
    for uri in magnets {
        let _ = sender.send(EngineCommand::AddMagnet(uri));
    }
    let _ = sender.send(EngineCommand::Wake);
    let _ = stream.write_all(&[ACK]);
    let _ = stream.flush();
}

fn connect(endpoint: &Endpoint, timeout: Duration) -> Option<TcpStream> {
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), endpoint.port);
    let stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    Some(stream)
}

fn ping(endpoint: &Endpoint) -> bool {
    let Some(mut stream) = connect(endpoint, Duration::from_millis(250)) else {
        return false;
    };
    client_handshake(&mut stream, &endpoint.token).is_ok()
}

pub fn start_ipc_server(data_dir: &Path, sender: EngineCommandSender) -> Result<IpcServer> {
    fs::create_dir_all(data_dir)
        .with_context(|| format!("не удалось создать {}", data_dir.display()))?;
    let file = port_file(data_dir);
    if let Some(endpoint) = read_endpoint(data_dir)
        && ping(&endpoint)
    {
        bail!("RustLoad уже запущен");
    }

    let listener =
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("не удалось открыть IPC порт")?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;
    let token = new_token();
    let endpoint = Endpoint { port, token };
    write_endpoint(&file, &endpoint)?;

    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();
    let join = thread::Builder::new()
        .name("rustload-ipc".to_owned())
        .spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => handle_client(stream, &endpoint.token, &sender),
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => break,
                }
            }
        })
        .context("не удалось запустить IPC поток")?;

    Ok(IpcServer {
        stop,
        join: Some(join),
        port_file: file,
    })
}

pub fn forward_items_to_running(data_dir: &Path, items: &[String]) -> Result<bool> {
    if items.len() > MAX_PATHS {
        return Ok(false);
    }
    if items.iter().any(|text| text.len() > MAX_PATH_LEN) {
        return Ok(false);
    }
    let Some(endpoint) = read_endpoint(data_dir) else {
        return Ok(false);
    };
    let Some(mut stream) = connect(&endpoint, Duration::from_millis(500)) else {
        return Ok(false);
    };

    let exchange = (|| -> io::Result<()> {
        client_handshake(&mut stream, &endpoint.token)?;
        stream.write_all(&(items.len() as u32).to_le_bytes())?;
        for text in items {
            stream.write_all(&(text.len() as u32).to_le_bytes())?;
            stream.write_all(text.as_bytes())?;
        }
        stream.flush()?;
        let mut ack = [0u8; 1];
        stream.read_exact(&mut ack)?;
        if ack[0] == ACK {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::InvalidData, "bad ack"))
        }
    })();
    Ok(exchange.is_ok())
}

pub fn forward_items_with_retry(data_dir: &Path, items: &[String]) -> Result<bool> {
    for _ in 0..15 {
        if forward_items_to_running(data_dir, items)? {
            return Ok(true);
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(false)
}

pub fn forward_to_running(data_dir: &Path, paths: &[PathBuf]) -> Result<bool> {
    let items: Vec<String> = paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    forward_items_to_running(data_dir, &items)
}

pub fn forward_with_retry(data_dir: &Path, paths: &[PathBuf]) -> Result<bool> {
    let items: Vec<String> = paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    forward_items_with_retry(data_dir, &items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::EngineCommand;
    use crate::test_support::{TempDir, write_file};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use tokio::sync::mpsc::unbounded_channel;

    #[test]
    fn server_forwards_paths_and_wake() {
        let tmp = TempDir::new("ipc-paths");
        let (tx, mut rx) = unbounded_channel::<EngineCommand>();
        let server = start_ipc_server(tmp.path(), tx.clone()).unwrap();
        assert!(tmp.join("ipc.port").is_file());

        let paths = vec![
            PathBuf::from(r"C:\Downloads\a.torrent"),
            PathBuf::from(r"C:\Downloads\b.torrent"),
        ];
        assert!(forward_to_running(tmp.path(), &paths).unwrap());
        match rx.try_recv().unwrap() {
            EngineCommand::AddPaths(received) => assert_eq!(received, paths),
            other => panic!("expected AddPaths, got {other:?}"),
        }
        assert!(matches!(rx.try_recv().unwrap(), EngineCommand::Wake));
        assert!(rx.try_recv().is_err());

        assert!(forward_to_running(tmp.path(), &[]).unwrap());
        assert!(matches!(rx.try_recv().unwrap(), EngineCommand::Wake));
        assert!(rx.try_recv().is_err());

        let err = start_ipc_server(tmp.path(), tx)
            .err()
            .expect("second server must fail");
        assert!(err.to_string().contains("уже запущен"), "{err}");

        server.shutdown();
        assert!(!forward_to_running(tmp.path(), &paths).unwrap());
        assert!(!tmp.join("ipc.port").exists());

        let (tx2, _rx2) = unbounded_channel();
        let restarted = start_ipc_server(tmp.path(), tx2).unwrap();
        restarted.shutdown();
    }

    #[test]
    fn garbage_or_dead_port_returns_false() {
        let tmp = TempDir::new("ipc-dead");
        write_file(&tmp.join("ipc.port"), b"not-a-port");
        assert!(!forward_to_running(tmp.path(), &[]).unwrap());

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        write_file(&tmp.join("ipc.port"), port.to_string().as_bytes());
        assert!(!forward_to_running(tmp.path(), &[PathBuf::from("x.torrent")]).unwrap());
        assert!(!forward_to_running(tmp.path(), &[]).unwrap());
    }

    #[test]
    fn stale_port_reused_by_foreign_listener_is_replaced() {
        let tmp = TempDir::new("ipc-foreign");
        let foreign = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = foreign.local_addr().unwrap().port();
        let token = new_token();
        write_endpoint(&tmp.join("ipc.port"), &Endpoint { port, token }).unwrap();

        let foreign_thread = std::thread::spawn(move || {
            let (mut stream, _) = foreign.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_millis(500)))
                .unwrap();
            let mut buf = [0u8; 8 + TOKEN_LEN + 4];
            let n = stream.read(&mut buf).unwrap_or(0);
            let received = buf[..n].to_vec();
            let _ = stream.write_all(b"NOT-RUSTLOAD-ACK");
            let _ = stream.flush();
            received
        });

        assert!(!forward_to_running(tmp.path(), &[PathBuf::from("secret.torrent")]).unwrap());
        let received = foreign_thread.join().unwrap();
        assert_eq!(
            received.len(),
            8 + TOKEN_LEN,
            "paths must not be sent before hello ack"
        );
        assert!(!received.windows(13).any(|w| w == b"secret.torrent"));

        let (tx, mut rx) = unbounded_channel::<EngineCommand>();
        let server = start_ipc_server(tmp.path(), tx).unwrap();
        let endpoint = read_endpoint(tmp.path()).unwrap();
        assert_ne!(endpoint.token, token);
        assert!(forward_to_running(tmp.path(), &[PathBuf::from("ok.torrent")]).unwrap());
        assert!(matches!(rx.try_recv().unwrap(), EngineCommand::AddPaths(_)));
        server.shutdown();
    }

    #[test]
    fn forward_waits_for_starting_instance() {
        let tmp = TempDir::new("ipc-retry");
        let (tx, mut rx) = unbounded_channel::<EngineCommand>();
        let dir = tmp.path().to_path_buf();
        let starter = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            let server = start_ipc_server(&dir, tx).unwrap();
            std::thread::sleep(Duration::from_millis(800));
            server.shutdown();
        });
        let paths = vec![PathBuf::from(r"C:\Downloads\late.torrent")];
        assert!(forward_with_retry(tmp.path(), &paths).unwrap());
        match rx.try_recv().unwrap() {
            EngineCommand::AddPaths(received) => assert_eq!(received, paths),
            other => panic!("expected AddPaths, got {other:?}"),
        }
        starter.join().unwrap();
    }

    #[test]
    fn server_forwards_magnet_links() {
        let tmp = TempDir::new("ipc-magnet");
        let (tx, mut rx) = unbounded_channel::<EngineCommand>();
        let server = start_ipc_server(tmp.path(), tx).unwrap();
        let magnet =
            "magnet:?xt=urn:btih:cab507494d02ebb1178b38f2e9d7be299c86b862".to_owned();
        let items = vec![
            r"C:\Downloads\a.torrent".to_owned(),
            magnet.clone(),
            "not a source".to_owned(),
        ];
        assert!(forward_items_to_running(tmp.path(), &items).unwrap());
        match rx.try_recv().unwrap() {
            EngineCommand::AddPaths(received) => {
                assert_eq!(received, vec![PathBuf::from(r"C:\Downloads\a.torrent")]);
            }
            other => panic!("expected AddPaths, got {other:?}"),
        }
        match rx.try_recv().unwrap() {
            EngineCommand::AddMagnet(received) => assert_eq!(received, magnet),
            other => panic!("expected AddMagnet, got {other:?}"),
        }
        assert!(matches!(rx.try_recv().unwrap(), EngineCommand::Wake));
        assert!(rx.try_recv().is_err());
        server.shutdown();
    }

    #[test]
    fn wrong_token_is_rejected_without_forwarding() {
        let tmp = TempDir::new("ipc-token");
        let (tx, mut rx) = unbounded_channel::<EngineCommand>();
        let server = start_ipc_server(tmp.path(), tx).unwrap();
        let mut endpoint = read_endpoint(tmp.path()).unwrap();
        endpoint.token = [7u8; TOKEN_LEN];
        write_endpoint(&tmp.join("ipc.port"), &endpoint).unwrap();
        assert!(!forward_to_running(tmp.path(), &[PathBuf::from("a.torrent")]).unwrap());
        assert!(rx.try_recv().is_err());
        server.shutdown();
    }
}
