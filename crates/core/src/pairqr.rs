//! The pairing QR code: what the host shows next to the 6-digit code, and how a phone reads it.
//!
//! The code is `onyx://pair?host=<address>&port=<port>&fp=<sha256 of the host's certificate>&code=<6 digits>`.
//! It carries the same things a person would type and compare by eye (address, code, fingerprint), so the
//! phone still sends only the HMAC proof bound to that fingerprint, never the code itself.

use crate::error::{OnyxError, Result};
use std::net::{IpAddr, UdpSocket};

/// What a pairing QR code carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingLink {
    /// The host's address on the home network (IPv4, IPv6 or a name).
    pub host: String,
    pub port: u16,
    /// Full SHA-256 fingerprint of the host's certificate, 64 lowercase hex digits.
    pub fingerprint: String,
    /// The 6-digit pairing code.
    pub code: String,
}

impl PairingLink {
    /// `ip:port` (IPv6 in brackets), ready for `RemoteClient::pair_with_host`.
    pub fn address(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

const SCHEME: &str = "onyx://pair?";

fn bad_qr() -> OnyxError {
    OnyxError::Invalid(
        "That isn't an Onyx Studio pairing code. Scan the code shown on your PC under Settings, then Devices."
            .into(),
    )
}

/// Builds the text inside the QR code.
pub fn pairing_uri(host: &str, port: u16, fingerprint: &str, code: &str) -> String {
    format!("{SCHEME}host={host}&port={port}&fp={fingerprint}&code={code}")
}

/// Reads the text of a scanned QR code. Anything that is not exactly a pairing link is refused.
pub fn parse_pairing_uri(text: &str) -> Result<PairingLink> {
    let query = text.trim().strip_prefix(SCHEME).ok_or_else(bad_qr)?;
    let (mut host, mut port, mut fp, mut code) = (None, None, None, None);
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').ok_or_else(bad_qr)?;
        let slot = match k {
            "host" => &mut host,
            "port" => &mut port,
            "fp" => &mut fp,
            "code" => &mut code,
            _ => return Err(bad_qr()),
        };
        if slot.replace(v).is_some() {
            return Err(bad_qr());
        }
    }
    let host = host.ok_or_else(bad_qr)?;
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
    let port: u16 = port.and_then(|p| p.parse().ok()).filter(|p| *p > 0).ok_or_else(bad_qr)?;
    let fp = fp.ok_or_else(bad_qr)?;
    let code = code.ok_or_else(bad_qr)?;
    let fp_ok = fp.len() == 64 && fp.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'));
    let code_ok = code.len() == 6 && code.chars().all(|c| c.is_ascii_digit());
    if !(host_ok && fp_ok && code_ok) {
        return Err(bad_qr());
    }
    Ok(PairingLink {
        host: host.into(),
        port,
        fingerprint: fp.into(),
        code: code.into(),
    })
}

/// Draws `text` as a QR code (SVG, dark squares on a white card so cameras read it in either theme).
pub fn qr_svg(text: &str) -> Result<String> {
    use qrcode::render::svg;
    let code = qrcode::QrCode::new(text.as_bytes())
        .map_err(|e| OnyxError::Invalid(format!("Couldn't make the pairing code picture: {e}")))?;
    Ok(code
        .render::<svg::Color>()
        .min_dimensions(224, 224)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

/// This computer's address on the home network, if it has one. Nothing is sent: connecting a UDP socket
/// only asks the operating system which network card it would use.
pub fn lan_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FP: &str = "ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12";

    #[test]
    fn encodes_and_parses_back() {
        let uri = pairing_uri("192.168.1.20", 47600, FP, "482913");
        assert_eq!(uri, format!("onyx://pair?host=192.168.1.20&port=47600&fp={FP}&code=482913"));
        let link = parse_pairing_uri(&uri).unwrap();
        assert_eq!(link.address(), "192.168.1.20:47600");
        assert_eq!(link.fingerprint, FP);
        assert_eq!(link.code, "482913");
    }

    #[test]
    fn ipv6_gets_brackets() {
        let link = parse_pairing_uri(&pairing_uri("fe80::1", 47600, FP, "000001")).unwrap();
        assert_eq!(link.address(), "[fe80::1]:47600");
    }

    #[test]
    fn anything_else_is_refused() {
        let ok = pairing_uri("192.168.1.20", 47600, FP, "482913");
        for bad in [
            "https://example.com".to_string(),
            "onyx://pair".to_string(),
            "onyx://pair?host=a&port=1&code=123456".to_string(),
            ok.replace("code=482913", "code=48291"),
            ok.replace("code=482913", "code=48291x"),
            ok.replace(FP, &FP.to_uppercase()),
            ok.replace(FP, &FP[..60]),
            ok.replace("port=47600", "port=0"),
            ok.replace("port=47600", "port=70000"),
            ok.replace("host=192.168.1.20", "host=evil.com/x"),
            ok.replace("host=192.168.1.20", "host="),
            format!("{ok}&extra=1"),
            format!("{ok}&host=other"),
        ] {
            assert!(parse_pairing_uri(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_picture_is_an_svg() {
        let svg = qr_svg(&pairing_uri("192.168.1.20", 47600, FP, "482913")).unwrap();
        assert!(svg.contains("<svg"));
    }
}
