use sha2::{Digest, Sha256};
use std::net::SocketAddr;

pub trait LoopbackPeerVerifier: Send + Sync {
    fn verify_same_user(&self, peer: SocketAddr, local: SocketAddr) -> bool;
}

pub struct OsLoopbackPeerVerifier;

impl LoopbackPeerVerifier for OsLoopbackPeerVerifier {
    fn verify_same_user(&self, peer: SocketAddr, local: SocketAddr) -> bool {
        if !peer.ip().is_loopback() || !local.ip().is_loopback() {
            return false;
        }
        verify_same_user_os(peer, local)
    }
}

pub fn default_loopback_peer_verifier() -> std::sync::Arc<dyn LoopbackPeerVerifier> {
    std::sync::Arc::new(OsLoopbackPeerVerifier)
}

pub fn bridge_identity_proof(auth_token: &str, nonce: &str) -> String {
    let digest = hmac_sha256(auth_token.as_bytes(), nonce.as_bytes());
    base16ct::lower::encode_string(&digest)
}

pub fn verify_bridge_identity_proof(auth_token: &str, nonce: &str, proof: &str) -> bool {
    if !is_valid_proof_nonce(nonce) || proof.is_empty() {
        return false;
    }
    let expected = bridge_identity_proof(auth_token, nonce);
    constant_time_eq::constant_time_eq(expected.as_bytes(), proof.as_bytes())
}

pub fn is_valid_proof_nonce(nonce: &str) -> bool {
    let len = nonce.len();
    (16..=128).contains(&len)
        && nonce
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        key_block[..hashed.len()].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for index in 0..BLOCK_SIZE {
        ipad[index] ^= key_block[index];
        opad[index] ^= key_block[index];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let outer_digest = outer.finalize();
    let mut output = [0u8; 32];
    output.copy_from_slice(&outer_digest);
    output
}

#[cfg(target_os = "macos")]
fn verify_same_user_os(peer: SocketAddr, local: SocketAddr) -> bool {
    let current_uid = nix::unistd::Uid::current().as_raw();
    let output = match std::process::Command::new("lsof")
        .args([
            "-nP",
            "-a",
            &format!("-iTCP:{}", peer.port()),
            "-sTCP:ESTABLISHED",
            "-F",
            "upn",
        ])
        .output()
    {
        Ok(output) if output.status.success() => output,
        _ => return false,
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    lsof_output_confirms_client_uid(&stdout, peer, local, current_uid)
}

#[cfg(any(target_os = "macos", test))]
fn lsof_output_confirms_client_uid(
    stdout: &str,
    peer: SocketAddr,
    local: SocketAddr,
    expected_uid: u32,
) -> bool {
    let expected_name = format!(
        "{}->{}",
        format_lsof_endpoint(peer),
        format_lsof_endpoint(local)
    );
    let mut active_uid: Option<u32> = None;
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix('p') {
            let _ = rest;
            active_uid = None;
        } else if let Some(rest) = line.strip_prefix('u') {
            active_uid = rest.parse::<u32>().ok();
        } else if let Some(rest) = line.strip_prefix('n') {
            if rest == expected_name && active_uid == Some(expected_uid) {
                return true;
            }
        }
    }
    false
}

#[cfg(any(target_os = "macos", test))]
fn format_lsof_endpoint(addr: SocketAddr) -> String {
    match addr {
        SocketAddr::V4(v4) => format!("{}:{}", v4.ip(), v4.port()),
        SocketAddr::V6(v6) => format!("[{}]:{}", v6.ip(), v6.port()),
    }
}

#[cfg(target_os = "linux")]
fn verify_same_user_os(peer: SocketAddr, local: SocketAddr) -> bool {
    let current_uid = nix::unistd::Uid::current().as_raw();
    let path = match (peer, local) {
        (SocketAddr::V4(_), SocketAddr::V4(_)) => "/proc/net/tcp",
        (SocketAddr::V6(_), SocketAddr::V6(_)) => "/proc/net/tcp6",
        _ => return false,
    };
    let Ok(contents) = std::fs::read_to_string(path) else {
        return false;
    };
    proc_net_tcp_confirms_client_uid(&contents, peer, local, current_uid)
}

#[cfg(any(target_os = "linux", test))]
fn proc_net_tcp_confirms_client_uid(
    contents: &str,
    peer: SocketAddr,
    local: SocketAddr,
    expected_uid: u32,
) -> bool {
    let Some(expected_local) = format_proc_net_endpoint(peer) else {
        return false;
    };
    let Some(expected_remote) = format_proc_net_endpoint(local) else {
        return false;
    };
    for line in contents.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 8 {
            continue;
        }
        if fields[1].eq_ignore_ascii_case(&expected_local)
            && fields[2].eq_ignore_ascii_case(&expected_remote)
            && fields[3] == "01"
            && fields[7].parse::<u32>().ok() == Some(expected_uid)
        {
            return true;
        }
    }
    false
}

#[cfg(any(target_os = "linux", test))]
fn format_proc_net_endpoint(addr: SocketAddr) -> Option<String> {
    match addr {
        SocketAddr::V4(v4) => {
            let octets = v4.ip().octets();
            let ip_word = u32::from_ne_bytes(octets);
            Some(format!("{ip_word:08X}:{:04X}", v4.port()))
        }
        SocketAddr::V6(v6) => {
            let octets = v6.ip().octets();
            let mut encoded = String::with_capacity(32);
            for chunk in octets.as_chunks::<4>().0 {
                let word = u32::from_ne_bytes(*chunk);
                encoded.push_str(&format!("{word:08X}"));
            }
            Some(format!("{encoded}:{:04X}", v6.port()))
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn verify_same_user_os(_peer: SocketAddr, _local: SocketAddr) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    #[test]
    fn bridge_identity_proof_verifies_matching_token_and_rejects_wrong_token() {
        let nonce = "0123456789abcdef0123456789abcdef";
        let proof = bridge_identity_proof("secret-bridge-token", nonce);
        assert!(verify_bridge_identity_proof(
            "secret-bridge-token",
            nonce,
            &proof
        ));
        assert!(!verify_bridge_identity_proof("wrong-token", nonce, &proof));
        assert!(!verify_bridge_identity_proof(
            "secret-bridge-token",
            "short",
            &proof
        ));
    }

    #[test]
    fn lsof_parser_matches_client_direction_not_server_socket() {
        let peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 51196);
        let local = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 51195);
        let server_only = "p100\nu501\nf5\nn127.0.0.1:51195->127.0.0.1:51196\n";
        assert!(!lsof_output_confirms_client_uid(
            server_only,
            peer,
            local,
            501
        ));

        let other_user = "p100\nu501\nf5\nn127.0.0.1:51195->127.0.0.1:51196\np200\nu502\nf4\nn127.0.0.1:51196->127.0.0.1:51195\n";
        assert!(!lsof_output_confirms_client_uid(
            other_user, peer, local, 501
        ));

        let same_user = "p100\nu501\nf5\nn127.0.0.1:51195->127.0.0.1:51196\np200\nu501\nf4\nn127.0.0.1:51196->127.0.0.1:51195\n";
        assert!(lsof_output_confirms_client_uid(same_user, peer, local, 501));
    }

    #[test]
    fn proc_net_tcp_parser_matches_client_uid_and_rejects_other_uid() {
        let peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 51196);
        let local = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 51195);
        let peer_hex = format_proc_net_endpoint(peer).unwrap();
        let local_hex = format_proc_net_endpoint(local).unwrap();
        let table = format!(
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: {peer_hex} {local_hex} 01 00000000:00000000 00:00000000 00000000  1000        0 12345\n"
        );
        assert!(proc_net_tcp_confirms_client_uid(&table, peer, local, 1000));
        assert!(!proc_net_tcp_confirms_client_uid(&table, peer, local, 1001));
    }
}
