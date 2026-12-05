//! Server addresses with an optional TCP port, for the providers that
//! connect to a server of the user: SFTP (`sftp.rs`) and the NAS drives of
//! Synology and QNAP (`nas.rs`).
//!
//! The user can type the port in the address (`host:port`, `[ipv6]:port`)
//! or in its own field (`with_port`). The values go to rclone through its
//! local API, never on a command line, but the checks still refuse anything
//! that is not a host name, an IPv4 address, or an IPv6 address: a value
//! such as `-oProxyCommand=x` never reaches rclone.

use std::net::Ipv6Addr;

/// The host and the port of a server address: `host`, `host:port`,
/// `[ipv6]`, `[ipv6]:port`, or a plain IPv6 address without a port. The
/// host is a name, an IPv4 address, or an IPv6 address (without the
/// brackets, as rclone wants it). `schemes` are the prefixes that the user
/// may type before the address, for example `sftp://`. None for a value
/// that is not a server address.
pub fn host_port(input: &str, schemes: &[&str]) -> Option<(String, Option<u16>)> {
    let mut input = input.trim();
    for scheme in schemes {
        if input.len() >= scheme.len() && input[..scheme.len()].eq_ignore_ascii_case(scheme) {
            input = &input[scheme.len()..];
            break;
        }
    }
    // An IPv6 address in brackets, with an optional port after it.
    if let Some(rest) = input.strip_prefix('[') {
        let (ip, after) = rest.split_once(']')?;
        let ip: Ipv6Addr = ip.parse().ok()?;
        let port = match after {
            "" => None,
            _ => Some(port_number(after.strip_prefix(':')?)?),
        };
        return Some((ip.to_string(), port));
    }
    // A plain IPv6 address has more than one colon, and no port.
    if input.matches(':').count() > 1 {
        let ip: Ipv6Addr = input.parse().ok()?;
        return Some((ip.to_string(), None));
    }
    let (host, port) = match input.split_once(':') {
        Some((host, port)) => (host, Some(port_number(port)?)),
        None => (input, None),
    };
    let host = host.to_ascii_lowercase();
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    host_ok.then_some((host, port))
}

/// A TCP port from 1 to 65535, only digits.
fn port_number(input: &str) -> Option<u16> {
    if input.is_empty() || input.len() > 5 || !input.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    input.parse::<u16>().ok().filter(|p| *p > 0)
}

/// The value of a port field: None when it is not valid, `Some(None)` when
/// it is empty (the default port of the protocol).
pub fn port(input: &str) -> Option<Option<u16>> {
    match input.trim() {
        "" => Some(None),
        p => port_number(p).map(Some),
    }
}

/// The server address and the port field together. The port can be in
/// the address or in the field; when it is in both, the two must be the
/// same. None when one of them is not valid, or when they differ.
pub fn with_port(
    server: &str,
    port_field: &str,
    schemes: &[&str],
) -> Option<(String, Option<u16>)> {
    let (host, in_address) = host_port(server, schemes)?;
    let in_field = port(port_field)?;
    match (in_address, in_field) {
        (Some(a), Some(f)) if a != f => None,
        (a, f) => Some((host, a.or(f))),
    }
}

/// The address as people write it: `host`, `host:port`, `[ipv6]:port`.
pub fn display(host: &str, port: Option<u16>) -> String {
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    match port {
        Some(port) => format!("{host}:{port}"),
        None => host,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SFTP: &[&str] = &["sftp://"];

    #[test]
    fn addresses_with_ports_are_read() {
        let ok = |input: &str, host: &str, port: Option<u16>| {
            assert_eq!(
                host_port(input, SFTP),
                Some((host.to_string(), port)),
                "{input}"
            );
        };
        ok("nas.local", "nas.local", None);
        ok(" NAS.Local:2222 ", "nas.local", Some(2222));
        ok("SFTP://nas.local:22", "nas.local", Some(22));
        ok("192.168.1.10:65535", "192.168.1.10", Some(65535));
        ok("[2001:db8::1]:2222", "2001:db8::1", Some(2222));
        ok("[2001:DB8::1]", "2001:db8::1", None);
        ok("fd00::10", "fd00::10", None);
        ok("[::1]:4450", "::1", Some(4450));
        for input in [
            "",
            ":22",
            "host:",
            "host:0",
            "host:65536",
            "host:022222",
            "host:22x",
            "host:+22",
            "-oProxyCommand=x",
            "user@host",
            "host/path",
            "ho st",
            "https://host",
            "[2001:db8::1]2222",
            "[2001:db8::1]:",
            "[not-ipv6]:22",
            "2001:db8::1:2222:x",
            "fe80::1%eth0",
            "[::1",
        ] {
            assert_eq!(host_port(input, SFTP), None, "{input:?}");
        }
    }

    #[test]
    fn the_port_field_goes_with_the_address() {
        let both = |server: &str, port: &str| with_port(server, port, SFTP);
        assert_eq!(both("nas", ""), Some(("nas".into(), None)));
        assert_eq!(both("nas", " 2222 "), Some(("nas".into(), Some(2222))));
        assert_eq!(both("nas:2222", ""), Some(("nas".into(), Some(2222))));
        assert_eq!(both("nas:2222", "2222"), Some(("nas".into(), Some(2222))));
        assert_eq!(both("[::1]", "2222"), Some(("::1".into(), Some(2222))));
        assert_eq!(both("nas:2222", "22"), None);
        assert_eq!(both("nas", "0"), None);
        assert_eq!(both("nas", "ssh"), None);
        assert_eq!(both("", "22"), None);
        assert_eq!(port(""), Some(None));
        assert_eq!(port("70000"), None);
    }

    #[test]
    fn addresses_are_shown_with_brackets_for_ipv6() {
        assert_eq!(display("nas.local", None), "nas.local");
        assert_eq!(display("nas.local", Some(2222)), "nas.local:2222");
        assert_eq!(display("2001:db8::1", Some(22)), "[2001:db8::1]:22");
    }
}
