//! The stand-in for Brawlback's server as this crate's tests start it: on Windows behind a named pipe, elsewhere
//! on TCP.

use ppo_brawlback::testing::FakeBrawlback;

/// Over TCP, a stretch in which the PC held connections to itself up (docs/ci.md, "Launcher tests") made every test
/// here fail and wait 30 s or more for connections to get through before it was run again; pipes are not held up.
pub async fn start() -> FakeBrawlback {
    #[cfg(windows)]
    {
        FakeBrawlback::start_on_pipe(|port, pipe| ppo_http::conn::test_ports::set(port, Some(pipe))).await
    }
    #[cfg(not(windows))]
    {
        FakeBrawlback::start().await
    }
}
