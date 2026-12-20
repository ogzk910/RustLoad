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

const MAX_PATHS: usize = 64;
const MAX_PATH_LEN: usize = 32767;
const ACK: u8 = 0x01;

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

fn read_port_file(data_dir: &Path) -> Option<u16> {
    let text = fs::read_to_string(port_file(data_dir)).ok()?;
    text.trim().parse::<u16>().ok()
}

fn is_server_alive(port: u16) -> bool {
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
}

fn read_u32(stream: &mut TcpStream) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    stream.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn handle_client(mut stream: TcpStream, sender: &EngineCommandSender) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let count = match read_u32(&mut stream) {
        Ok(count) if count as usize <= MAX_PATHS => count as usize,
        _ => return,
    };
    let mut paths = Vec::with_capacity(count);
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
            Ok(path) => paths.push(PathBuf::from(path)),
            Err(_) => return,
        }
    }
    if !paths.is_empty() {
        let _ = sender.send(EngineCommand::AddPaths(paths));
    }
    let _ = sender.send(EngineCommand::Wake);
    let _ = stream.write_all(&[ACK]);
    let _ = stream.flush();
}

pub fn start_ipc_server(data_dir: &Path, sender: EngineCommandSender) -> Result<IpcServer> {
    fs::create_dir_all(data_dir)
        .with_context(|| format!("не удалось создать {}", data_dir.display()))?;
    let file = port_file(data_dir);
    if let Some(port) = read_port_file(data_dir)
        && is_server_alive(port)
    {
        bail!("RustLoad уже запущен");
    }

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("не удалось открыть IPC порт")?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;
    fs::write(&file, port.to_string())
        .with_context(|| format!("не удалось записать {}", file.display()))?;

    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();
    let join = thread::Builder::new()
        .name("rustload-ipc".to_owned())
        .spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => handle_client(stream, &sender),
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

pub fn forward_to_running(data_dir: &Path, paths: &[PathBuf]) -> Result<bool> {
    if paths.len() > MAX_PATHS {
        return Ok(false);
    }
    let Some(port) = read_port_file(data_dir) else {
        return Ok(false);
    };
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return Ok(false);
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let mut encoded: Vec<String> = Vec::with_capacity(paths.len());
    for path in paths {
        let text = path.to_string_lossy().into_owned();
        if text.len() > MAX_PATH_LEN {
            return Ok(false);
        }
        encoded.push(text);
    }

    let write_all = (|| -> io::Result<()> {
        stream.write_all(&(encoded.len() as u32).to_le_bytes())?;
        for text in &encoded {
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
    Ok(write_all.is_ok())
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
}
