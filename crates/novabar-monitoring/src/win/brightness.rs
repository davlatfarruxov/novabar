//! Windows brightness: WMI for built-in panels, DDC/CI for external monitors.

use std::mem::ManuallyDrop;

use novabar_core::{BrightnessInfo, BrightnessSource, Metric};
use windows::core::{w, BSTR};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::Com::{
    CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4, VT_UI1};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator,
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
};

const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;

pub struct Brightness {
    wmi: Option<IWbemServices>,
}

fn variant_u8(v: u8) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 { vt: VT_UI1, Anonymous: VARIANT_0_0_0 { bVal: v }, ..Default::default() }),
        },
    }
}

fn variant_i32(v: i32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 { vt: VT_I4, Anonymous: VARIANT_0_0_0 { lVal: v }, ..Default::default() }),
        },
    }
}

impl Brightness {
    /// Requires COM initialised on this thread.
    pub fn new() -> Self {
        Self { wmi: connect().ok() }
    }

    fn first(&self, query: &str) -> Option<IWbemClassObject> {
        let svc = self.wmi.as_ref()?;
        // SAFETY: COM calls on live interfaces; out-array sized 1.
        unsafe {
            let en: IEnumWbemClassObject = svc
                .ExecQuery(&BSTR::from("WQL"), &BSTR::from(query), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)
                .ok()?;
            let mut objs = [None];
            let mut n = 0u32;
            let _ = en.Next(WBEM_INFINITE, &mut objs, &mut n);
            if n == 1 {
                objs[0].take()
            } else {
                None
            }
        }
    }

    fn wmi_level(&self) -> Option<u8> {
        let obj = self.first("SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active=TRUE")?;
        let mut v = VARIANT::default();
        // SAFETY: reading a property into a VARIANT we own.
        unsafe { obj.Get(w!("CurrentBrightness"), 0, &mut v, None, None).ok()? };
        u32::try_from(&v).ok().map(|x| x.min(100) as u8)
    }

    fn wmi_set(&self, percent: u8) -> Result<(), String> {
        let svc = self.wmi.as_ref().ok_or("WMI unavailable")?;
        let target = self.first("SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=TRUE").ok_or("no brightness methods")?;
        // SAFETY: standard WMI method invocation with an in-parameter instance.
        unsafe {
            let mut path = VARIANT::default();
            target.Get(w!("__PATH"), 0, &mut path, None, None).map_err(|e| e.to_string())?;
            let path = BSTR::try_from(&path).map_err(|e| e.to_string())?;
            let mut class: Option<IWbemClassObject> = None;
            svc.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), Default::default(), None, Some(&mut class), None)
                .map_err(|e| e.to_string())?;
            let class = class.ok_or("class missing")?;
            let mut in_sig: Option<IWbemClassObject> = None;
            class.GetMethod(w!("WmiSetBrightness"), 0, &mut in_sig, std::ptr::null_mut()).map_err(|e| e.to_string())?;
            let params = in_sig.ok_or("signature missing")?.SpawnInstance(0).map_err(|e| e.to_string())?;
            params.Put(w!("Timeout"), 0, &variant_i32(0), 0).map_err(|e| e.to_string())?;
            params.Put(w!("Brightness"), 0, &variant_u8(percent), 0).map_err(|e| e.to_string())?;
            svc.ExecMethod(&path, &BSTR::from("WmiSetBrightness"), Default::default(), None, &params, None, None)
                .map_err(|e| e.to_string())
        }
    }

    /// Run `f` on the primary monitor's first physical monitor (DDC/CI).
    fn with_ddc<R>(f: impl FnOnce(&PHYSICAL_MONITOR) -> Option<R>) -> Option<R> {
        // SAFETY: monitor handles are created and destroyed here.
        unsafe {
            let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut n = 0u32;
            GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut n).ok()?;
            if n == 0 {
                return None;
            }
            let mut mons = vec![PHYSICAL_MONITOR::default(); n as usize];
            GetPhysicalMonitorsFromHMONITOR(hmon, &mut mons).ok()?;
            let r = f(&mons[0]);
            let _ = DestroyPhysicalMonitors(&mons);
            r
        }
    }

    fn ddc_level() -> Option<u8> {
        Self::with_ddc(|m| {
            let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
            // SAFETY: valid physical monitor handle and out-pointers.
            (unsafe { GetMonitorBrightness(m.hPhysicalMonitor, &mut lo, &mut cur, &mut hi) } != 0 && hi > lo)
                .then(|| crate::brightness::percent((cur - lo) as u64, (hi - lo) as u64))
        })
    }

    fn ddc_set(percent: u8) -> Result<(), String> {
        Self::with_ddc(|m| {
            let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
            // SAFETY: as above.
            unsafe {
                if GetMonitorBrightness(m.hPhysicalMonitor, &mut lo, &mut cur, &mut hi) == 0 || hi <= lo {
                    return None;
                }
                let value = lo + crate::brightness::raw_for(percent, (hi - lo) as u64) as u32;
                (SetMonitorBrightness(m.hPhysicalMonitor, value) != 0).then_some(())
            }
        })
        .ok_or_else(|| "monitor does not accept DDC/CI brightness".to_owned())
    }

    pub fn sample(&self) -> Metric<BrightnessInfo> {
        if let Some(p) = self.wmi_level() {
            return Metric::Value(BrightnessInfo { percent: p, source: BrightnessSource::Internal, writable: true });
        }
        match Self::ddc_level() {
            Some(p) => Metric::Value(BrightnessInfo { percent: p, source: BrightnessSource::External, writable: true }),
            None => Metric::Unsupported,
        }
    }

    pub fn step(&self, delta: i8) -> Result<(), String> {
        let current = self.sample();
        let Metric::Value(info) = current else { return Err("brightness not adjustable on this display".into()) };
        let target = (info.percent as i16 + delta as i16).clamp(1, 100) as u8;
        match info.source {
            BrightnessSource::Internal => self.wmi_set(target),
            BrightnessSource::External => Self::ddc_set(target),
        }
    }
}

fn connect() -> windows::core::Result<IWbemServices> {
    // SAFETY: documented WMI connection sequence on a COM-initialised thread.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let svc = locator.ConnectServer(&BSTR::from("ROOT\\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)?;
        CoSetProxyBlanket(&svc, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
        Ok(svc)
    }
}
