//! The `code` Node gives a socket's error (`ECONNREFUSED`, ...): the socket part of
//! `ppo_common::node_error::code_of`, here so that this crate depends on no other of the port and
//! `ppo-common` can be built on it (PORT_NOTES.md, "How each client switches"). The names must stay those
//! of that table (libuv's).

use std::io;

pub fn code_of(err: &io::Error) -> &'static str {
    #[cfg(windows)]
    if let Some(raw) = err.raw_os_error() {
        match raw {
            64 | 10054 => return "ECONNRESET",     // ERROR_NETNAME_DELETED, WSAECONNRESET
            121 | 10060 => return "ETIMEDOUT",     // ERROR_SEM_TIMEOUT, WSAETIMEDOUT
            1225 | 10061 => return "ECONNREFUSED", // ERROR_CONNECTION_REFUSED, WSAECONNREFUSED
            1231 | 10051 => return "ENETUNREACH",  // ERROR_NETWORK_UNREACHABLE, WSAENETUNREACH
            1236 | 10053 => return "ECONNABORTED", // ERROR_CONNECTION_ABORTED, WSAECONNABORTED
            10013 => return "EACCES",
            10048 => return "EADDRINUSE",
            10049 => return "EADDRNOTAVAIL",
            10057 => return "ENOTCONN",
            10058 => return "EPIPE",
            10065 => return "EHOSTUNREACH",
            _ => {}
        }
    }
    match err.kind() {
        io::ErrorKind::ConnectionRefused => "ECONNREFUSED",
        io::ErrorKind::ConnectionReset => "ECONNRESET",
        io::ErrorKind::ConnectionAborted => "ECONNABORTED",
        io::ErrorKind::TimedOut => "ETIMEDOUT",
        io::ErrorKind::AddrInUse => "EADDRINUSE",
        io::ErrorKind::AddrNotAvailable => "EADDRNOTAVAIL",
        io::ErrorKind::NetworkUnreachable => "ENETUNREACH",
        io::ErrorKind::HostUnreachable => "EHOSTUNREACH",
        io::ErrorKind::NotConnected => "ENOTCONN",
        io::ErrorKind::BrokenPipe => "EPIPE",
        io::ErrorKind::PermissionDenied => "EACCES",
        // A local socket (`socketPath`) that is not there.
        io::ErrorKind::NotFound => "ENOENT",
        _ => "UNKNOWN",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_socket_errors_as_node() {
        assert_eq!(code_of(&io::Error::from(io::ErrorKind::ConnectionRefused)), "ECONNREFUSED");
        assert_eq!(code_of(&io::Error::from(io::ErrorKind::ConnectionReset)), "ECONNRESET");
        #[cfg(windows)]
        {
            assert_eq!(code_of(&io::Error::from_raw_os_error(10061)), "ECONNREFUSED");
            assert_eq!(code_of(&io::Error::from_raw_os_error(64)), "ECONNRESET");
            assert_eq!(code_of(&io::Error::from_raw_os_error(10065)), "EHOSTUNREACH");
        }
    }
}
