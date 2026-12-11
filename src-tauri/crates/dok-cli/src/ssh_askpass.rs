// Added for Dok. Licensed under Apache-2.0.
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const MAX_PROMPT: usize = 4096;
const MAX_ANSWER: u64 = 1023;

pub fn run(address: &str, token: &str) -> io::Result<()> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "Invalid SSH askpass request");
    let address: SocketAddr = address.parse().map_err(|_| invalid())?;
    if !address.ip().is_loopback()
        || token.len() != 32
        || !token.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(invalid());
    }
    let mut args = std::env::args_os().skip(1);
    let prompt = args.next().ok_or_else(invalid)?;
    let prompt = prompt.to_string_lossy();
    let hint = std::env::var("SSH_ASKPASS_PROMPT").ok();
    if args.next().is_some() || prompt.len() > MAX_PROMPT || hint.as_deref() == Some("none") {
        return Err(invalid());
    }
    let mut socket = TcpStream::connect_timeout(&address, Duration::from_secs(2))?;
    socket.set_read_timeout(Some(Duration::from_secs(185)))?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.write_all(token.as_bytes())?;
    socket.write_all(&[u8::from(hint.as_deref() == Some("confirm"))])?;
    socket.write_all(&(prompt.len() as u16).to_be_bytes())?;
    socket.write_all(prompt.as_bytes())?;

    let mut status = [0];
    socket.read_exact(&mut status)?;
    if status != [1] {
        return Err(invalid());
    }
    let mut answer = Vec::new();
    socket.take(MAX_ANSWER + 1).read_to_end(&mut answer)?;
    if answer.len() as u64 > MAX_ANSWER || answer.contains(&b'\n') || answer.contains(&b'\r') {
        return Err(invalid());
    }
    let mut stdout = io::stdout().lock();
    stdout.write_all(&answer)?;
    stdout.write_all(b"\n")?;
    stdout.flush()
}
