//! The game's two ends: rows from `grizzco-lab game-state --serve`, a child that holds the one
//! reader of the emulator's memory, and action lines to the replay port.

use crate::control::Action;
use anyhow::{Context, Result, bail};
use gameplay_data::state::{FILE_HEADER_BYTES, FileHeader, Layout, Row};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// The state reader as a child
pub struct Rows {
    child: Child,
    to: ChildStdin,
    from: ChildStdout,
    /// The state file's header, as the reader wrote it
    pub header: [u8; FILE_HEADER_BYTES],
    layout: Layout,
    buffer: Vec<u8>,
}

impl Rows {
    /// Start the reader of a memory socket with the lab's binary
    pub fn start(lab: &Path, socket: &Path, own_shots: bool) -> Result<Self> {
        let mut command = Command::new(lab);
        command
            .args(["game-state", "--socket"])
            .arg(socket)
            .arg("--serve");
        if own_shots {
            command.arg("--own-shots");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("starting {}", lab.display()))?;
        let to = child.stdin.take().context("no stdin")?;
        let mut from = child.stdout.take().context("no stdout")?;
        let mut header = [0; FILE_HEADER_BYTES];
        from.read_exact(&mut header)
            .context("the state reader said nothing")?;
        let layout = FileHeader::parse(&header)?.layout;
        Ok(Self {
            child,
            to,
            from,
            header,
            layout,
            buffer: Vec::new(),
        })
    }

    /// The newest row and its bytes as `state.bin` keeps them, none when no present came since
    /// the last
    pub fn newest(&mut self) -> Result<Option<(Row, &[u8])>> {
        self.to.write_all(b"\n")?;
        self.to.flush()?;
        let mut head = [0; 2];
        self.from
            .read_exact(&mut head)
            .context("the state reader ended")?;
        let size = usize::from(u16::from_le_bytes(head));
        if size == 0 {
            return Ok(None);
        }
        self.buffer.clear();
        self.buffer.extend_from_slice(&head);
        self.buffer.resize(size, 0);
        self.from.read_exact(&mut self.buffer[2..])?;
        match Row::parse(&self.buffer, &self.layout) {
            Some((row, _)) => Ok(Some((row, &self.buffer))),
            None => bail!("a row that does not read"),
        }
    }
}

impl Drop for Rows {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The replay port. Closing it gives the controller back.
pub struct Pad {
    stream: TcpStream,
}

impl Pad {
    /// Connect to a `host:port`
    pub fn connect(address: &str) -> Result<Self> {
        let stream =
            TcpStream::connect(address).with_context(|| format!("connecting {address}"))?;
        stream.set_nodelay(true)?;
        Ok(Self { stream })
    }

    /// Send a line
    pub fn send(&mut self, action: &Action) -> Result<()> {
        self.stream.write_all(action.line().as_bytes())?;
        Ok(())
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        let _ = self.stream.write_all(b"{\"mix\":true,\"buttons\":[]}\n");
    }
}
