use super::*;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::Duration;

fn pair() -> Result<(UnixStream, Port)> {
    let (host, device) = UnixStream::pair()?;
    host.set_read_timeout(Some(Duration::from_secs(5)))?;
    host.set_write_timeout(Some(Duration::from_secs(5)))?;
    device.set_nonblocking(true)?;
    Ok((host, Port::new(File::from(OwnedFd::from(device)))))
}

fn start(host: &mut UnixStream, json: &[u8], size: u64) -> Result<()> {
    host.write_all(b"BAY1")?;
    host.write_all(&(json.len() as u32).to_be_bytes())?;
    host.write_all(json)?;
    host.write_all(&size.to_be_bytes())?;
    Ok(())
}

#[test]
fn rejects_oversized_input_before_accepting_a_payload() -> Result<()> {
    let (mut host, port) = pair()?;
    start(&mut host, br#"["portable-load"]"#, MAX_BYTES + 1)?;
    assert!(!request(&port, port.header()?)?);
    let mut reply = [0; 5];
    host.read_exact(&mut reply)?;
    assert_eq!(&reply, b"ERROR");
    Ok(())
}

#[test]
fn forbidden_commands_consume_one_frame_without_starting_a_shell_or_shutdown() -> Result<()> {
    for json in [
        r#"["portable-open"]"#,
        r#"["shutdown", "now"]"#,
        r#"["shutdown"]"#,
        r#"["exec", "--"]"#,
        r#"["exec", "/bin/sh"]"#,
    ] {
        let (mut host, port) = pair()?;
        start(&mut host, json.as_bytes(), 4)?;
        thread::scope(|scope| -> Result<()> {
            let sender = scope.spawn(move || -> Result<()> {
                let mut ready = [0; 5];
                host.read_exact(&mut ready)?;
                assert_eq!(&ready, b"READY");
                host.write_all(b"BAY1")?;
                let mut reply = [0; 12];
                host.read_exact(&mut reply)?;
                assert_eq!(&reply[..4], &1_u32.to_be_bytes());
                assert_eq!(&reply[4..], &[0; 8]);
                Ok(())
            });
            assert!(!request(&port, port.header()?)?);
            sender.join().unwrap()
        })?;
    }
    Ok(())
}

#[test]
fn pumps_binary_input_and_output_larger_than_both_pipes() -> Result<()> {
    let (mut host, port) = pair()?;
    let bytes: Vec<_> = (0..524_288).map(|i| (i % 251) as u8).collect();
    let mut output = Vec::new();
    let mut input = (&port).take(bytes.len() as u64);
    let (code, size) = thread::scope(|scope| -> Result<_> {
        let writer = scope.spawn(|| host.write_all(&bytes));
        let result = execute(
            &mut Command::new("/bin/cat"),
            &mut input,
            &mut output,
            MAX_BYTES,
        )?;
        writer.join().unwrap()?;
        Ok(result)
    })?;
    assert_eq!((code, size), (0, bytes.len() as u64));
    assert_eq!(output, bytes);
    Ok(())
}
