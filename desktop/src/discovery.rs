//! Announces this PC on the local network (mDNS `_headsetbridge._udp`), so phones find it
//! without typing an address, and find it again after its IP changes (matched by `fp`).

use mdns_sd::{ServiceDaemon, ServiceInfo};

pub const SERVICE_TYPE: &str = "_headsetbridge._udp.local.";

pub struct Advertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Advertiser {
    /// TXT: `fp` = PC certificate fingerprint (hex), `name` = PC name, `v` = protocol version.
    pub fn start(pc_name: &str, fp_hex: &str, port: u16) -> Result<Self, String> {
        let daemon = ServiceDaemon::new().map_err(|e| e.to_string())?;
        // Instance names must be unique on the LAN: suffix with the fingerprint prefix.
        let instance = format!("{pc_name} {}", &fp_hex[..6]);
        let host = format!("hb-{}.local.", &fp_hex[..12]);
        let props = [("fp", fp_hex), ("name", pc_name), ("v", "1")];
        let info = ServiceInfo::new(SERVICE_TYPE, &instance, &host, "", port, &props[..]).map_err(|e| e.to_string())?.enable_addr_auto();
        let fullname = info.get_fullname().to_string();
        daemon.register(info).map_err(|e| e.to_string())?;
        Ok(Self { daemon, fullname })
    }
}

impl Drop for Advertiser {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdns_sd::ServiceEvent;
    use std::time::{Duration, Instant};

    #[test]
    fn advertised_service_is_browsable() {
        let fp = "ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12";
        let _ad = Advertiser::start("Test PC", fp, 47999).expect("advertise");
        let browser = ServiceDaemon::new().unwrap();
        let rx = browser.browse(SERVICE_TYPE).unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut found = false;
        while Instant::now() < deadline {
            if let Ok(ServiceEvent::ServiceResolved(s)) = rx.recv_timeout(Duration::from_millis(500)) {
                if s.get_property_val_str("fp") == Some(fp) {
                    assert_eq!(s.get_port(), 47999);
                    assert_eq!(s.get_property_val_str("name"), Some("Test PC"));
                    found = true;
                    break;
                }
            }
        }
        let _ = browser.shutdown();
        assert!(found, "service not seen on the LAN");
    }
}
