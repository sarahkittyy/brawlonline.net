//! For tests (of this crate and of the crates that make requests through it); nothing of the launcher calls it.
//!
//! **A listener's first connection.** This PC at times drops the first TCP connection to a 127.0.0.1 listener that
//! was just opened, for every program (PORTING.md, the test gotchas: plain Python saw 2 of 40 new listeners time
//! out after 21 s, one take 2 s, and minutes later 0 of 750). [`warm`] and [`warm_std`] make that first connection
//! themselves before a test's stand-in server takes any: each try waits [`WARM_TRY`] and is given up when it did
//! not get through, then after [`WARM_PAUSE`] the next try is a new connection. What they answer is how many tries
//! did not get through (each is also printed), for the test's own count of what it had to do again. A listener that takes no
//! connection in [`WARM_TRIES`] tries fails the test there, with that said.
//!
//! Call it after binding and before the server's accept loop starts: the connection it makes is accepted and
//! closed here (a connection that was made is waited for on the listener's side up to [`WARM_ACCEPT`]: on this PC it
//! was seen to arrive there seconds after the client had it), as are any others already waiting, so a server that
//! numbers its connections starts from its first real one.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// How long one try waits for its connection.
pub const WARM_TRY: Duration = Duration::from_secs(2);
/// The pause after a try that did not get through (a held-up stretch lasts seconds: tries one after the other,
/// failing in 300 ms each, would all fall in it).
pub const WARM_PAUSE: Duration = Duration::from_secs(1);
/// How many tries before the listener is taken as broken (30 to 90 s).
pub const WARM_TRIES: u32 = 30;
/// How long a connection that was made is waited for on the listener's side (it was seen to take seconds).
pub const WARM_ACCEPT: Duration = Duration::from_secs(30);

fn slow_accept(address: SocketAddr, began: Instant) {
    if began.elapsed() > Duration::from_millis(500) {
        println!("warm: a connection to {address} was made but taken off the listener's queue only after {:?}", began.elapsed());
    }
}

static FAILED: AtomicU32 = AtomicU32::new(0);

/// How many tries of [`warm`] and [`warm_std`] in this process did not get through.
pub fn warm_retries() -> u32 {
    FAILED.load(Ordering::Relaxed)
}

fn report(address: SocketAddr, failed: u32) {
    FAILED.fetch_add(failed, Ordering::Relaxed);
    if failed > 0 {
        println!("warm: the first connection to {address} did not get through {failed} {} (tried again)", if failed == 1 { "time" } else { "times" });
    }
}

/// Warms a tokio listener on 127.0.0.1 (above): the number of tries that did not get through.
pub async fn warm(listener: &tokio::net::TcpListener) -> u32 {
    let address = listener.local_addr().expect("the listener's address");
    let mut failed = 0;
    loop {
        let why = match tokio::time::timeout(WARM_TRY, tokio::net::TcpStream::connect(address)).await {
            Err(_) => Some(format!("not connected in {WARM_TRY:?}")),
            Ok(Err(err)) => Some(format!("connect: {err}")),
            Ok(Ok(stream)) => {
                // Made: it is taken off the listener's queue however long that takes (else the server would take it
                // as its first connection).
                let began = Instant::now();
                let accepted = tokio::time::timeout(WARM_ACCEPT, listener.accept()).await;
                drop(stream);
                slow_accept(address, began);
                match accepted {
                    Ok(Ok(_)) => None,
                    Ok(Err(err)) => Some(format!("accept: {err}")),
                    Err(_) => Some(format!("connected, not accepted in {WARM_ACCEPT:?}")),
                }
            }
        };
        let Some(why) = why else { break };
        failed += 1;
        println!("warm: a connection to {address} did not get through: {why} (try {failed})");
        assert!(failed < WARM_TRIES, "warm: no connection to {address} got through in {WARM_TRIES} tries");
        tokio::time::sleep(WARM_PAUSE).await;
    }
    // Connections of tries given up that got through after all.
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    while let std::task::Poll::Ready(Ok(_)) = listener.poll_accept(&mut cx) {}
    report(address, failed);
    failed
}

/// Warms a std listener on 127.0.0.1 (above): the number of tries that did not get through. The listener is
/// left blocking.
pub fn warm_std(listener: &std::net::TcpListener) -> u32 {
    let address = listener.local_addr().expect("the listener's address");
    listener.set_nonblocking(true).expect("a non-blocking listener");
    let mut failed = 0;
    loop {
        let connected = std::net::TcpStream::connect_timeout(&address, WARM_TRY);
        let mut accepted = None;
        if connected.is_ok() {
            // (made: taken off the queue however long that takes, as in `warm`)
            let began = Instant::now();
            while accepted.is_none() && began.elapsed() < WARM_ACCEPT {
                match listener.accept() {
                    Ok(pair) => accepted = Some(pair),
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            slow_accept(address, began);
        }
        let why = match (&connected, &accepted) {
            (Ok(_), Some(_)) => None,
            (Err(err), _) => Some(format!("connect: {err}")),
            (Ok(_), None) => Some(format!("connected, not accepted in {WARM_ACCEPT:?}")),
        };
        drop((connected, accepted));
        let Some(why) = why else { break };
        failed += 1;
        println!("warm: a connection to {address} did not get through: {why} (try {failed})");
        assert!(failed < WARM_TRIES, "warm: no connection to {address} got through in {WARM_TRIES} tries");
        std::thread::sleep(WARM_PAUSE);
    }
    while listener.accept().is_ok() {}
    listener.set_nonblocking(false).expect("a blocking listener");
    report(address, failed);
    failed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_warmed_listener_hands_the_next_connection_to_its_server() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tries = warm(&listener).await;
        let address = listener.local_addr().unwrap();
        let (client, server) = tokio::join!(tokio::net::TcpStream::connect(address), listener.accept());
        let (client, (server, _)) = (client.unwrap(), server.unwrap());
        assert_eq!(server.peer_addr().unwrap(), client.local_addr().unwrap(), "the server's first connection is the client's ({tries} tries failed)");

        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        warm_std(&std_listener);
        let client = std::net::TcpStream::connect(std_listener.local_addr().unwrap()).unwrap();
        let (server, _) = std_listener.accept().unwrap();
        assert_eq!(server.peer_addr().unwrap(), client.local_addr().unwrap());
    }
}
