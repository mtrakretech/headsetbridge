//! The addresses of this PC that phones can connect to, and what kind of network each is.

use crate::theme::{accent, accent2, muted};
use eframe::egui::Color32;

/// What kind of network a PC address belongs to, so people can tell them apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NicKind {
    Wifi,
    Usb,
    Ethernet,
    Vpn,
    Mobile,
    Other,
}

impl NicKind {
    pub fn label(self) -> &'static str {
        match self {
            NicKind::Wifi => "Wi-Fi",
            NicKind::Usb => "USB tethering",
            NicKind::Ethernet => "Ethernet cable",
            NicKind::Vpn => "VPN",
            NicKind::Mobile => "Mobile modem",
            NicKind::Other => "Network",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            NicKind::Wifi => "Use this when your phone is on the same Wi-Fi.",
            NicKind::Usb => "Use this when the phone is plugged in by USB with tethering on.",
            NicKind::Ethernet => "This PC's wired connection. Works when the phone is on the same router.",
            NicKind::Vpn => "Only works when the phone is on the same VPN.",
            NicKind::Mobile => "A mobile-data modem. Phones usually can't reach this.",
            NicKind::Other => "Try this if the others don't work.",
        }
    }
    pub fn color(self) -> Color32 {
        match self {
            NicKind::Wifi => accent2(),
            NicKind::Usb => crate::theme::OK,
            NicKind::Ethernet => accent(),
            _ => muted(),
        }
    }
    pub fn order(self) -> u8 {
        match self {
            NicKind::Wifi => 0,
            NicKind::Usb => 1,
            NicKind::Ethernet => 2,
            NicKind::Vpn => 3,
            NicKind::Mobile => 4,
            NicKind::Other => 5,
        }
    }
}

/// One address of this PC a phone can connect to.
#[derive(Clone, Debug)]
pub struct Nic {
    pub ip: std::net::IpAddr,
    pub name: String,
    pub kind: NicKind,
}

/// Wi-Fi, cable, USB… from the adapter's name (Linux `wlp3s0`, `enp5s0`; Windows "Wi-Fi", "Ethernet 2").
pub fn classify_nic(name: &str, wireless: bool) -> NicKind {
    let n = name.to_ascii_lowercase();
    let starts = |ps: &[&str]| ps.iter().any(|p| n.starts_with(p));
    let has = |ps: &[&str]| ps.iter().any(|p| n.contains(p));
    if has(&["tailscale", "nordlynx", "wireguard", "openvpn", "vpn", "proton"]) || starts(&["tun", "tap", "wg", "zt", "ppp", "utun"]) {
        NicKind::Vpn
    } else if starts(&["usb", "rndis", "ipheth"]) || has(&["rndis", "remote ndis", "tether"]) {
        NicKind::Usb
    } else if wireless || starts(&["wl", "wlan", "wifi", "ath"]) || has(&["wi-fi", "wifi", "wireless", "wlan"]) {
        NicKind::Wifi
    } else if starts(&["ww", "rmnet", "cdc-wdm"]) || has(&["mobile", "cellular", "broadband"]) {
        NicKind::Mobile
    } else if starts(&["en", "eth", "em"]) || has(&["ethernet", "local area", "lan"]) {
        NicKind::Ethernet
    } else {
        NicKind::Other
    }
}

fn is_wireless_nic(name: &str) -> bool {
    std::path::Path::new("/sys/class/net").join(name).join("wireless").exists()
}

/// The addresses of this PC that phones may connect to, best first.
pub fn nics() -> Vec<Nic> {
    let mut v: Vec<Nic> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback() && i.ip().is_ipv4() && !i.is_link_local() && !is_virtual_nic(&i.name))
        .map(|i| {
            let kind = classify_nic(&i.name, cfg!(target_os = "linux") && is_wireless_nic(&i.name));
            Nic { ip: i.ip(), name: i.name, kind }
        })
        .collect();
    v.sort_by_key(|n| n.kind.order());
    v
}

/// True when two IPv4 addresses are on the same /24 (so both reach the same router).
pub fn same_subnet(a: std::net::IpAddr, b: std::net::IpAddr) -> bool {
    match (a, b) {
        (std::net::IpAddr::V4(a), std::net::IpAddr::V4(b)) => a.octets()[..3] == b.octets()[..3],
        _ => false,
    }
}

/// Container/VM bridges a phone can never reach: listing them only confuses the connect page.
fn is_virtual_nic(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["docker", "br-", "veth", "virbr", "lxc", "lxd", "vmnet", "vboxnet", "podman", "cni", "flannel", "kube"].iter().any(|p| name.starts_with(p))
        // Windows adapter names: Hyper-V/WSL switches, VirtualBox, VMware, VPN-free loopbacks.
        || ["vethernet", "virtualbox", "vmware", "hyper-v", "loopback pseudo", "bluetooth network"].iter().any(|p| lower.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapters_are_told_apart() {
        assert_eq!(classify_nic("enp5s0", false), NicKind::Ethernet);
        assert_eq!(classify_nic("wlxcc79cfa9d7dc", false), NicKind::Wifi);
        assert_eq!(classify_nic("wlp3s0", false), NicKind::Wifi);
        assert_eq!(classify_nic("Wi-Fi", false), NicKind::Wifi);
        assert_eq!(classify_nic("Ethernet 2", false), NicKind::Ethernet);
        assert_eq!(classify_nic("tailscale0", false), NicKind::Vpn);
        assert_eq!(classify_nic("usb0", false), NicKind::Usb);
        assert_eq!(classify_nic("eth1", true), NicKind::Wifi, "sysfs says wireless");
    }
}
