//! The network packages main/network_diagnostics.ts uses, as far as it uses them: `stun`,
//! `@xmcl/nat-api` and `network-default-gateway`, with the small XML and HTTP readers they need.

pub mod default_gateway;
pub mod http1;
pub mod nat_api;
pub mod stun;
pub mod xml;
