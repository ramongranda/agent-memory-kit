mod protocol;

use std::io::{self, Write};

fn main() -> io::Result<()> {
    let mut packet = io::stdout().lock();
    packet.write_all(&protocol::PREFIX.to_be_bytes())?;
    packet.write_all(b"payload")
}
