//! TCP/TLS connection and Telnet negotiation on a background thread.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use native_tls::{HandshakeError, Protocol, TlsConnector, TlsStream};

use proto5250::{ClientTelnetEvent, Record, TelnetClient, RECORD_TYPE_AFTERGLOW, RECORD_TYPE_GDS};
use tracing::{debug, info, warn};

#[derive(Debug, Clone)]
pub struct NetConfig {
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub afterglow: bool,
    pub terminal_type: String,
    pub device_name: Option<String>,
}

#[derive(Debug)]
pub enum NetEvent {
    Connecting,
    Connected,
    Negotiated,
    Record(Record),
    /// Logical Afterglow record (no Telnet escapes).
    Afterglow(Vec<u8>),
    Disconnected(String),
    Error(String),
}

#[derive(Debug)]
pub enum NetCommand {
    Send(Vec<u8>),
    Disconnect,
}

pub struct NetHandle {
    pub events: Receiver<NetEvent>,
    cmd_tx: Sender<NetCommand>,
}

impl NetHandle {
    pub fn spawn(cfg: NetConfig) -> Self {
        let (event_tx, events) = mpsc::sync_channel(128);
        let (cmd_tx, cmd_rx) = mpsc::channel();
        thread::spawn(move || net_thread(cfg, event_tx, cmd_rx));
        Self { events, cmd_tx }
    }

    pub fn send_bytes(&self, bytes: Vec<u8>) {
        let _ = self.cmd_tx.send(NetCommand::Send(bytes));
    }

    pub fn send_record(&self, record: &Record) {
        self.send_bytes(record.encode_wire());
    }

    pub fn disconnect(&self) {
        let _ = self.cmd_tx.send(NetCommand::Disconnect);
    }

    pub fn try_recv(&self) -> Result<NetEvent, TryRecvError> {
        self.events.try_recv()
    }
}

enum Transport {
    Plain(TcpStream),
    Tls(TlsStream<TcpStream>),
}

impl Transport {
    fn send(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Plain(stream) => stream.write_all(bytes),
            Self::Tls(stream) => {
                stream.write_all(bytes)?;
                stream.flush()
            }
        }
    }

    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Tls(stream) => stream.read(buf),
        }
    }

    fn close(&mut self) {
        match self {
            Self::Plain(stream) => {
                let _ = stream.shutdown(Shutdown::Both);
            }
            Self::Tls(stream) => {
                let _ = stream.shutdown();
                let _ = stream.get_ref().shutdown(Shutdown::Both);
            }
        }
    }
}

fn tls_connector() -> Result<TlsConnector, native_tls::Error> {
    // Use OS trust roots and the library's chain/hostname validation.
    TlsConnector::builder()
        .min_protocol_version(Some(Protocol::Tlsv12))
        .build()
}

fn tls_handshake(
    connector: &TlsConnector,
    host: &str,
    stream: TcpStream,
) -> Result<TlsStream<TcpStream>, String> {
    // A hard deadline, independent of how often the remote peer sends data.
    let deadline = Instant::now() + Duration::from_secs(10);
    stream.set_nonblocking(true).map_err(|e| e.to_string())?;
    let mut result = connector.connect(host, stream);
    loop {
        if Instant::now() >= deadline {
            return Err("Zeitlimit für TLS-Handshake überschritten".into());
        }
        match result {
            Ok(stream) => {
                stream
                    .get_ref()
                    .set_nonblocking(false)
                    .map_err(|e| e.to_string())?;
                return Ok(stream);
            }
            Err(HandshakeError::Failure(err)) => return Err(err.to_string()),
            Err(HandshakeError::WouldBlock(mid)) => {
                thread::sleep(Duration::from_millis(10));
                result = mid.handshake();
            }
        }
    }
}

fn net_thread(cfg: NetConfig, events: mpsc::SyncSender<NetEvent>, cmds: Receiver<NetCommand>) {
    let _ = events.send(NetEvent::Connecting);
    let addr = format!("{}:{}", cfg.host, cfg.port);
    info!(%addr, tls = cfg.tls, "connecting");
    use std::net::ToSocketAddrs;
    let connect = || {
        let mut last = std::io::Error::other("no addresses found");
        for address in (cfg.host.as_str(), cfg.port).to_socket_addrs()? {
            match TcpStream::connect_timeout(&address, Duration::from_secs(10)) {
                Ok(stream) => return Ok(stream),
                Err(err) => last = err,
            }
        }
        Err(last)
    };
    let stream = match connect() {
        Ok(s) => s,
        Err(e) => {
            let _ = events.send(NetEvent::Error(format!("connect failed: {e}")));
            return;
        }
    };

    if let Err(e) = stream.set_read_timeout(Some(Duration::from_millis(50))) {
        let _ = events.send(NetEvent::Error(format!("set_read_timeout: {e}")));
        return;
    }
    if let Err(e) = stream.set_write_timeout(Some(Duration::from_secs(10))) {
        let _ = events.send(NetEvent::Error(format!("set_write_timeout: {e}")));
        return;
    }

    // Never exchange Telnet data or report connection success until TLS has
    // authenticated the peer. An unsuccessful handshake has no TCP fallback.
    let mut stream = if cfg.tls {
        match tls_connector()
            .map_err(|e| e.to_string())
            .and_then(|connector| tls_handshake(&connector, &cfg.host, stream))
        {
            Ok(stream) => Transport::Tls(stream),
            Err(error) => {
                let _ = events.send(NetEvent::Error(format!("TLS: {error}")));
                return;
            }
        }
    } else {
        Transport::Plain(stream)
    };
    info!(%addr, tls = cfg.tls, "transport connected");
    let _ = events.send(NetEvent::Connected);
    let mut telnet =
        TelnetClient::new(cfg.terminal_type, cfg.device_name).with_afterglow(cfg.afterglow);
    let mut record_buf = Vec::new();
    let mut buf = [0u8; 8192];

    loop {
        // Outbound commands.
        loop {
            match cmds.try_recv() {
                Ok(NetCommand::Send(bytes)) => {
                    debug!(bytes = bytes.len(), "transport write");
                    if let Err(e) = stream.send(&bytes) {
                        let _ = events.send(NetEvent::Disconnected(format!("write: {e}")));
                        stream.close();
                        return;
                    }
                }
                Ok(NetCommand::Disconnect) => {
                    stream.close();
                    let _ = events.send(NetEvent::Disconnected("client disconnect".into()));
                    return;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    stream.close();
                    return;
                }
            }
        }

        match stream.read(&mut buf) {
            Ok(0) => {
                let _ = events.send(NetEvent::Disconnected("peer closed".into()));
                return;
            }
            Ok(n) => {
                debug!(bytes = n, "transport read");
                for ev in telnet.feed(&buf[..n]) {
                    match ev {
                        ClientTelnetEvent::Reply(r) => {
                            if let Err(e) = stream.send(&r) {
                                let _ = events
                                    .send(NetEvent::Disconnected(format!("telnet reply: {e}")));
                                return;
                            }
                        }
                        ClientTelnetEvent::Data(d) => {
                            if record_buf.len() + d.len() > u16::MAX as usize {
                                let _ = events.send(NetEvent::Error("oversized record".into()));
                                return;
                            }
                            record_buf.extend_from_slice(&d);
                        }
                        ClientTelnetEvent::RecordEnd => {
                            match Record::peek_type(&record_buf) {
                                Some(RECORD_TYPE_AFTERGLOW) if !cfg.afterglow => {}
                                Some(RECORD_TYPE_AFTERGLOW) => {
                                    debug!(bytes = record_buf.len(), "inbound Afterglow record");
                                    if events
                                        .send(NetEvent::Afterglow(record_buf.clone()))
                                        .is_err()
                                    {
                                        return;
                                    }
                                }
                                Some(RECORD_TYPE_GDS) => match Record::parse(&record_buf) {
                                    Ok(rec) => {
                                        debug!(
                                            opcode = rec.opcode,
                                            bytes = rec.payload.len(),
                                            "inbound record"
                                        );
                                        if events.send(NetEvent::Record(rec)).is_err() {
                                            return;
                                        }
                                    }
                                    Err(err) => {
                                        warn!(error = %err, bytes = record_buf.len(), "bad record");
                                    }
                                },
                                other => {
                                    warn!(?other, bytes = record_buf.len(), "unknown record type");
                                }
                            }
                            record_buf.clear();
                        }
                        ClientTelnetEvent::Negotiated => {
                            info!("telnet negotiation complete");
                            let _ = events.send(NetEvent::Negotiated);
                        }
                    }
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                // Idle; loop for commands.
            }
            Err(e) => {
                let _ = events.send(NetEvent::Disconnected(format!("read: {e}")));
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn tls_does_not_connect_to_a_plain_tcp_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut hello = [0; 4096];
            assert!(client.read(&mut hello).unwrap() > 0);
            client.write_all(b"Plain TCP service\r\n").unwrap();
        });
        let handle = NetHandle::spawn(NetConfig {
            host: "127.0.0.1".into(),
            port,
            tls: true,
            afterglow: false,
            terminal_type: "IBM-3179-2".into(),
            device_name: None,
        });
        assert!(matches!(
            handle.events.recv_timeout(Duration::from_secs(5)),
            Ok(NetEvent::Connecting)
        ));
        assert!(matches!(
            handle.events.recv_timeout(Duration::from_secs(5)),
            Ok(NetEvent::Error(message)) if message.starts_with("TLS:")
        ));
        assert!(matches!(
            handle.events.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        server.join().unwrap();
    }
}
