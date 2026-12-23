//! Bounded newline-delimited JSON. Never discard partial reads or writes.

use serde::{Serialize, de::DeserializeOwned};
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::net::TcpStream;
use std::sync::Arc;

pub(super) const CLIENT_LIMIT: usize = 1024;
pub(super) const SERVER_LIMIT: usize = 1024 * 1024;
pub(super) type Frame = Arc<[u8]>;

pub(super) fn encode(message: &impl Serialize, limit: usize) -> io::Result<Frame> {
    let mut bytes = serde_json::to_vec(message)?;
    if bytes.len() > limit {
        return Err(io::Error::new(ErrorKind::InvalidInput, "frame too large"));
    }
    bytes.push(b'\n');
    Ok(bytes.into())
}

pub(super) struct Channel {
    stream: BufReader<TcpStream>,
    partial: Vec<u8>,
    pending: Option<(Frame, usize)>,
}

impl Channel {
    pub(super) fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream: BufReader::new(stream),
            partial: Vec::new(),
            pending: None,
        })
    }

    pub(super) fn receive<T: DeserializeOwned>(&mut self, limit: usize) -> io::Result<Option<T>> {
        read_frame(&mut self.stream, &mut self.partial, limit)
    }

    /// Only one frame may be in flight per connection.
    pub(super) fn send(&mut self, frame: Frame) -> io::Result<()> {
        if !self.flush()? {
            return Err(ErrorKind::WouldBlock.into());
        }
        self.pending = Some((frame, 0));
        self.flush()?;
        Ok(())
    }

    /// Returns false if the socket would block.
    pub(super) fn flush(&mut self) -> io::Result<bool> {
        if let Some((frame, offset)) = &mut self.pending {
            while *offset < frame.len() {
                match self.stream.get_mut().write(&frame[*offset..]) {
                    Ok(0) => return Err(ErrorKind::WriteZero.into()),
                    Ok(n) => *offset += n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(false),
                    Err(e) => return Err(e),
                }
            }
            self.pending = None;
        }
        Ok(true)
    }
}

fn read_frame<T: DeserializeOwned>(
    reader: &mut impl BufRead,
    partial: &mut Vec<u8>,
    limit: usize,
) -> io::Result<Option<T>> {
    loop {
        let bytes = match reader.fill_buf() {
            Ok([]) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e),
        };
        let end = bytes.iter().position(|&b| b == b'\n');
        let count = end.unwrap_or(bytes.len());
        if partial.len() + count > limit {
            return Err(io::Error::new(ErrorKind::InvalidData, "frame too large"));
        }
        partial.extend_from_slice(&bytes[..count]);
        reader.consume(count + usize::from(end.is_some()));
        if end.is_some() {
            let result = serde_json::from_slice(partial);
            partial.clear();
            return Ok(Some(result?));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_coalesced_frames_obey_per_frame_limit() {
        let mut reader = BufReader::with_capacity(2, &b"123\n456\n7890"[..]);
        let mut partial = Vec::new();
        let mut next = || read_frame::<u32>(&mut reader, &mut partial, 3);
        assert_eq!(next().unwrap(), Some(123));
        assert_eq!(next().unwrap(), Some(456));
        assert_eq!(next().unwrap_err().kind(), ErrorKind::InvalidData);
    }
}
