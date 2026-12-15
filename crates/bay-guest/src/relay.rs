use crate::Result;
use socket2::{Domain, SockAddr, Socket, Type};
use std::io;
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

const PORT: u16 = 48891;

fn bridge(client: TcpStream) -> io::Result<()> {
    let host = Socket::new(Domain::from(libc::AF_VSOCK), Type::STREAM, None)?;
    host.connect_timeout(&SockAddr::vsock(2, PORT.into()), Duration::from_secs(5))?;
    thread::scope(|scope| {
        let (done, response) = mpsc::channel();
        scope.spawn(|| {
            let _ = io::copy(&mut &client, &mut &host);
            let _ = host.shutdown(Shutdown::Write);
        });
        let (mut client_ref, mut host_ref) = (&client, &host);
        scope.spawn(move || {
            let _ = io::copy(&mut host_ref, &mut client_ref);
            let _ = done.send(());
        });
        let _ = response.recv_timeout(Duration::from_secs(24 * 60 * 60));
        let _ = host.shutdown(Shutdown::Both);
        let _ = client.shutdown(Shutdown::Both);
    });
    Ok(())
}

pub(super) fn run() -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT))?;
    let slots = Arc::new(());
    for client in listener.incoming() {
        let client = client?;
        if Arc::strong_count(&slots) <= 32 {
            let permit = Arc::clone(&slots);
            thread::Builder::new().spawn(move || {
                let _ = bridge(client);
                drop(permit);
            })?;
        }
    }
    Ok(())
}
