//! main/network_report.ts.

use ppo_common::types::{NatType, PortMapping, Presence};
use serde::Serialize;

/// `NetworkDiagnostics`: the answer of the network check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkDiagnostics {
    pub address: String,
    pub cgnat: Presence,
    pub nat_type: NatType,
    pub port_mapping: PortMapping,
}

/// `Partial<NetworkDiagnostics>`: what a check has found so far.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PartialNetworkDiagnostics {
    pub address: Option<String>,
    pub cgnat: Option<Presence>,
    pub nat_type: Option<NatType>,
    pub port_mapping: Option<PortMapping>,
}

impl PartialNetworkDiagnostics {
    /// `Object.keys(diagnostics).length === 0`.
    pub fn is_empty(&self) -> bool {
        self.address.is_none() && self.cgnat.is_none() && self.nat_type.is_none() && self.port_mapping.is_none()
    }
}

impl From<NetworkDiagnostics> for PartialNetworkDiagnostics {
    fn from(d: NetworkDiagnostics) -> Self {
        Self { address: Some(d.address), cgnat: Some(d.cgnat), nat_type: Some(d.nat_type), port_mapping: Some(d.port_mapping) }
    }
}

/// How long a bug report waits for the network check before it goes without it.
pub const BUG_REPORT_NETWORK_TIMEOUT_MS: u64 = 12_000;

/// `diagnostics` (Help > Network Diagnostics' check) as network.txt of a bug report, so a report
/// about matchmaking says what kind of network the player is on. `None` or a part of it: what the
/// check had found when it ran out of time; `error` (its message): it failed.
pub fn network_report_text(diagnostics: Option<&PartialNetworkDiagnostics>, error: Option<&str>) -> String {
    let mut lines =
        vec!["Network check (the launcher's Network Diagnostics, run when the report was sent)".to_string(), String::new()];
    if let Some(error) = error {
        lines.push(format!("Failed: {error}"));
        return lines.join("\n") + "\n";
    }
    let seconds = BUG_REPORT_NETWORK_TIMEOUT_MS / 1000;
    let timed_out = format!("did not finish within {seconds} s");
    let Some(diagnostics) = diagnostics.filter(|d| !d.is_empty()) else {
        lines.push(format!("Did not finish within {seconds} s"));
        return lines.join("\n") + "\n";
    };
    // A check that ran past the timeout (often the traceroute) still writes what it had found.
    let PartialNetworkDiagnostics { address, nat_type, cgnat, port_mapping } = diagnostics;
    lines.push(format!(
        "Public address: {}",
        match address.as_deref() {
            None => timed_out.as_str(),
            Some("") => "unknown (STUN failed)",
            Some(address) => address,
        }
    ));
    lines.push(format!("NAT type: {}", or(nat_type.map(nat_type_text), &timed_out)));
    lines.push(format!("Carrier-grade NAT: {}", or(cgnat.map(cgnat_text), &timed_out)));
    lines.push(format!("UPnP: {}", or(port_mapping.map(|p| presence_text(p.upnp)), &timed_out)));
    lines.push(format!("NAT-PMP: {}", or(port_mapping.map(|p| presence_text(p.natpmp)), &timed_out)));
    lines.join("\n") + "\n"
}

fn or<'a>(value: Option<&'static str>, fallback: &'a str) -> &'a str {
    value.unwrap_or(fallback)
}

fn nat_type_text(nat_type: NatType) -> &'static str {
    match nat_type {
        NatType::Normal => "normal (the same public address and port toward two STUN servers)",
        NatType::Symmetric => {
            "symmetric (a new public address or port per destination: hole punching fails against strict routers)"
        }
        NatType::Failed => "unknown (the STUN check failed: UDP may be blocked)",
        NatType::Unknown => "unknown (both STUN servers had one address)",
    }
}

fn cgnat_text(cgnat: Presence) -> &'static str {
    match cgnat {
        Presence::Present => "likely (more than one hop to the public address: another NAT above the router)",
        Presence::Absent => "no (the public address is the next hop)",
        Presence::Failed => "unknown (the traceroute failed)",
        Presence::Unknown => "unknown",
    }
}

fn presence_text(presence: Presence) -> &'static str {
    match presence {
        Presence::Present => "the router answers",
        Presence::Absent => "no answer",
        Presence::Failed => "check failed",
        Presence::Unknown => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_each_finding() {
        let text = network_report_text(
            Some(&PartialNetworkDiagnostics {
                address: Some("203.0.113.7".into()),
                cgnat: Some(Presence::Present),
                nat_type: Some(NatType::Symmetric),
                port_mapping: Some(PortMapping { upnp: Presence::Absent, natpmp: Presence::Present }),
            }),
            None,
        );
        assert!(text.contains("Public address: 203.0.113.7\n"));
        assert!(text.contains("NAT type: symmetric ("));
        assert!(text.contains("Carrier-grade NAT: likely ("));
        assert!(text.contains("UPnP: no answer\n"));
        assert!(text.contains("NAT-PMP: the router answers\n"));
    }

    #[test]
    fn says_when_stun_failed() {
        let text = network_report_text(
            Some(&PartialNetworkDiagnostics {
                address: Some(String::new()),
                cgnat: Some(Presence::Failed),
                nat_type: Some(NatType::Failed),
                port_mapping: Some(PortMapping { upnp: Presence::Failed, natpmp: Presence::Failed }),
            }),
            None,
        );
        assert!(text.contains("Public address: unknown (STUN failed)"));
        assert!(text.contains("NAT type: unknown (the STUN check failed: UDP may be blocked)"));
    }

    #[test]
    fn says_when_the_check_timed_out_or_failed() {
        assert!(network_report_text(None, None).contains("Did not finish within 12 s"));
        assert!(network_report_text(None, Some("spawn tracert ENOENT")).contains("Failed: spawn tracert ENOENT"));
        assert!(network_report_text(Some(&PartialNetworkDiagnostics::default()), None).contains("Did not finish within 12 s"));
    }

    #[test]
    fn writes_what_a_check_that_timed_out_had_found() {
        // Bug report #221: the traceroute ran long and the report lost the NAT type STUN had found.
        let text = network_report_text(
            Some(&PartialNetworkDiagnostics {
                address: Some("129.81.255.94".into()),
                nat_type: Some(NatType::Symmetric),
                ..Default::default()
            }),
            None,
        );
        assert!(text.contains("Public address: 129.81.255.94\n"));
        assert!(text.contains("NAT type: symmetric ("));
        assert!(text.contains("Carrier-grade NAT: did not finish within 12 s\n"));
        assert!(text.contains("UPnP: did not finish within 12 s\n"));
        assert!(text.contains("NAT-PMP: did not finish within 12 s\n"));
    }
}
