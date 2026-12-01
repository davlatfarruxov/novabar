//! GPU usage via PDH "GPU Engine" counters, adapter info via DXGI.

use windows::core::{w, PCWSTR};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER,
    PDH_HQUERY, PDH_MORE_DATA,
};

use crate::gpu::luid_key;

const ERROR_SUCCESS: u32 = 0;
/// `PDH_FMT_NOCAP100` (pdh.h): don't clamp at 100; we sum per-process values ourselves.
const FMT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x0000_8000);

/// The adapter NovaBar reports on: the hardware adapter with the most
/// dedicated memory (the discrete GPU on hybrid laptops).
#[derive(Debug, Clone)]
pub struct Adapter {
    pub name: String,
    pub luid: String,
    pub dedicated_bytes: u64,
}

pub fn primary_adapter() -> Option<Adapter> {
    // SAFETY: standard DXGI enumeration; COM objects are released on drop.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut best: Option<Adapter> = None;
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else { break };
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let len = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
            let candidate = Adapter {
                name: String::from_utf16_lossy(&desc.Description[..len]).trim().to_owned(),
                luid: luid_key(desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart),
                dedicated_bytes: desc.DedicatedVideoMemory as u64,
            };
            if best.as_ref().is_none_or(|b| candidate.dedicated_bytes > b.dedicated_bytes) {
                best = Some(candidate);
            }
        }
        best
    }
}

/// `(instance name, value)` pairs from a wildcard counter.
pub type CounterItems = Vec<(String, f64)>;

pub struct PdhGpu {
    query: PDH_HQUERY,
    engine: PDH_HCOUNTER,
    memory: Option<PDH_HCOUNTER>,
}

// SAFETY: PDH handles are process-wide; used only from the sampler thread.
unsafe impl Send for PdhGpu {}

impl PdhGpu {
    /// Fails on systems without WDDM 2.x GPU counters (VMs, very old drivers).
    pub fn open() -> Option<Self> {
        // SAFETY: out-pointers are valid; handles are closed in Drop.
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != ERROR_SUCCESS {
                return None;
            }
            let mut engine = PDH_HCOUNTER::default();
            if PdhAddEnglishCounterW(query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut engine)
                != ERROR_SUCCESS
            {
                let _ = PdhCloseQuery(query);
                return None;
            }
            let mut mem = PDH_HCOUNTER::default();
            let memory = (PdhAddEnglishCounterW(query, w!("\\GPU Adapter Memory(*)\\Dedicated Usage"), 0, &mut mem)
                == ERROR_SUCCESS)
                .then_some(mem);
            // Rate counters need a first collection before values are valid.
            let _ = PdhCollectQueryData(query);
            Some(Self { query, engine, memory })
        }
    }

    /// Collect and return `(engine items, memory items)`.
    pub fn sample(&mut self) -> Option<(CounterItems, CounterItems)> {
        // SAFETY: valid query handle.
        if unsafe { PdhCollectQueryData(self.query) } != ERROR_SUCCESS {
            return None;
        }
        let engines = read_array(self.engine)?;
        let memory = self.memory.and_then(read_array).unwrap_or_default();
        Some((engines, memory))
    }
}

fn read_array(counter: PDH_HCOUNTER) -> Option<CounterItems> {
    // SAFETY: two-call pattern; the buffer is sized by the first call and
    // 8-byte aligned (Vec<u64>) for PDH_FMT_COUNTERVALUE_ITEM_W.
    unsafe {
        let mut bytes = 0u32;
        let mut count = 0u32;
        let rc = PdhGetFormattedCounterArrayW(counter, FMT, &mut bytes, &mut count, None);
        if rc != PDH_MORE_DATA && rc != ERROR_SUCCESS {
            return None;
        }
        if count == 0 {
            return Some(Vec::new());
        }
        let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(counter, FMT, &mut bytes, &mut count, Some(items))
            != ERROR_SUCCESS
        {
            return None;
        }
        let slice = std::slice::from_raw_parts(items, count as usize);
        Some(
            slice
                .iter()
                .filter(|i| i.FmtValue.CStatus == ERROR_SUCCESS)
                .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue))
                .collect(),
        )
    }
}

impl Drop for PdhGpu {
    fn drop(&mut self) {
        // SAFETY: closing the query we opened (also frees its counters).
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}
