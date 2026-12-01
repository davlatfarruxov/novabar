//! Wi-Fi connection and signal quality.
//!
//! * Windows: Native Wi-Fi API (WlanAPI), current-connection attributes.
//! * Linux: `/proc/net/wireless` link quality (out of 70) plus interface
//!   operstate; the SSID needs nl80211 and is reported as unknown.

#[cfg(not(windows))]
use novabar_core::{Metric, WifiInfo};

/// Parse `/proc/net/wireless`: returns `(interface, quality%)` per adapter.
#[cfg_attr(windows, allow(dead_code))]
pub fn parse_proc_wireless(text: &str) -> Vec<(String, u8)> {
    text.lines()
        .skip(2)
        .filter_map(|line| {
            let (iface, rest) = line.split_once(':')?;
            let link: f32 = rest.split_whitespace().nth(1)?.trim_end_matches('.').parse().ok()?;
            Some((iface.trim().to_owned(), ((link / 70.0) * 100.0).round().clamp(0.0, 100.0) as u8))
        })
        .collect()
}

#[cfg(target_os = "linux")]
pub fn sample_linux(root: &std::path::Path) -> Metric<Option<WifiInfo>> {
    let Ok(text) = std::fs::read_to_string(root.join("proc/net/wireless")) else {
        return Metric::Unsupported;
    };
    let adapters = parse_proc_wireless(&text);
    if adapters.is_empty() {
        return Metric::Unsupported;
    }
    for (iface, signal) in adapters {
        let state = std::fs::read_to_string(root.join(format!("sys/class/net/{iface}/operstate"))).unwrap_or_default();
        if state.trim() == "up" {
            return Metric::Value(Some(WifiInfo { ssid: None, signal }));
        }
    }
    Metric::Value(None)
}

#[cfg(windows)]
pub use win::Wlan;

#[cfg(windows)]
mod win {
    use novabar_core::{Metric, WifiInfo};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::NetworkManagement::WiFi::{
        wlan_interface_state_connected, wlan_intf_opcode_current_connection, WlanCloseHandle,
        WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
        WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST,
    };

    const OK: u32 = 0;

    pub struct Wlan {
        handle: Option<HANDLE>,
    }

    // SAFETY: the WLAN client handle is process-wide; used from the sampler thread only.
    unsafe impl Send for Wlan {}

    impl Wlan {
        /// `None` handle when the WLAN AutoConfig service is absent (no Wi-Fi hardware).
        pub fn open() -> Self {
            let mut negotiated = 0u32;
            let mut h = HANDLE::default();
            // SAFETY: out-pointers are valid; closed in Drop.
            let rc = unsafe { WlanOpenHandle(2, None, &mut negotiated, &mut h) };
            Self { handle: (rc == OK).then_some(h) }
        }

        pub fn sample(&self) -> Metric<Option<WifiInfo>> {
            let Some(h) = self.handle else { return Metric::Unsupported };
            // SAFETY: list and attribute buffers come from WlanAPI and are freed with WlanFreeMemory.
            unsafe {
                let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
                if WlanEnumInterfaces(h, None, &mut list) != OK || list.is_null() {
                    return Metric::Unsupported;
                }
                let count = (*list).dwNumberOfItems as usize;
                let infos = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), count);
                let mut result = if count == 0 { Metric::Unsupported } else { Metric::Value(None) };
                for info in infos {
                    if info.isState != wlan_interface_state_connected {
                        continue;
                    }
                    let mut size = 0u32;
                    let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
                    if WlanQueryInterface(h, &info.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None) == OK
                        && !data.is_null()
                        && size as usize >= std::mem::size_of::<WLAN_CONNECTION_ATTRIBUTES>()
                    {
                        let attrs = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                        let ssid = &attrs.wlanAssociationAttributes.dot11Ssid;
                        let len = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
                        let name = String::from_utf8_lossy(&ssid.ucSSID[..len]).into_owned();
                        let signal = attrs.wlanAssociationAttributes.wlanSignalQuality.min(100) as u8;
                        WlanFreeMemory(data);
                        result = Metric::Value(Some(WifiInfo { ssid: (!name.is_empty()).then_some(name), signal }));
                        break;
                    }
                    if !data.is_null() {
                        WlanFreeMemory(data);
                    }
                }
                WlanFreeMemory(list as *const core::ffi::c_void);
                result
            }
        }
    }

    impl Drop for Wlan {
        fn drop(&mut self) {
            if let Some(h) = self.handle.take() {
                // SAFETY: handle from WlanOpenHandle.
                unsafe {
                    WlanCloseHandle(h, None);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_net_wireless() {
        let text = "Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE\n \
                    face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22\n \
                    wlan0: 0000   56.  -54.  -256        0      0      0      0     12        0\n";
        assert_eq!(parse_proc_wireless(text), vec![("wlan0".to_owned(), 80)]);
        assert!(parse_proc_wireless("header\nheader\n").is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_fixture() {
        let root = std::env::temp_dir().join(format!("novabar-wifi-{}", std::process::id()));
        std::fs::create_dir_all(root.join("proc/net")).unwrap();
        std::fs::create_dir_all(root.join("sys/class/net/wlan0")).unwrap();
        std::fs::write(root.join("proc/net/wireless"), "h\nh\n wlan0: 0000   35.  -70.  -256  0 0 0 0 0 0\n").unwrap();
        std::fs::write(root.join("sys/class/net/wlan0/operstate"), "up\n").unwrap();
        assert_eq!(sample_linux(&root), Metric::Value(Some(WifiInfo { ssid: None, signal: 50 })));
        std::fs::write(root.join("sys/class/net/wlan0/operstate"), "down\n").unwrap();
        assert_eq!(sample_linux(&root), Metric::Value(None), "adapter present, not connected");
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(sample_linux(&root), Metric::Unsupported);
    }
}
