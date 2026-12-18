//! Dynamically loaded NVIDIA Management Library bridge for per-device clock
//! offsets. No NVML headers, SDK, service or bundled DLL are required: the
//! driver's system `nvml.dll` is used when present and loaded on demand.

use super::GpuOffsets;
use crate::domain::{GPU_CORE_MAX_MHZ, GPU_CORE_MIN_MHZ, GPU_MEM_MAX_MHZ, GPU_MEM_MIN_MHZ};
use std::ffi::{c_char, c_void, CStr};

type Init = unsafe extern "system" fn() -> i32;
type Shutdown = unsafe extern "system" fn() -> i32;
type GetHandle = unsafe extern "system" fn(u32, *mut *mut c_void) -> i32;
type GetOffsets = unsafe extern "system" fn(*mut c_void, *mut ClockOffset) -> i32;
type SetOffsets = unsafe extern "system" fn(*mut c_void, *const ClockOffset) -> i32;
type ErrorString = unsafe extern "system" fn(i32) -> *const c_char;

#[repr(C)]
#[derive(Clone, Copy)]
struct ClockOffset {
    version: u32,
    clock_type: i32,
    pstate: i32,
    offset_mhz: i32,
    min_mhz: i32,
    max_mhz: i32,
}

const NVML_SUCCESS: i32 = 0;
const CLOCK_GRAPHICS: i32 = 0;
const CLOCK_MEMORY: i32 = 2;
const OFFSET_VERSION: u32 = 24 | (1 << 24);

impl ClockOffset {
    fn request(clock_type: i32, offset_mhz: i32) -> Self {
        Self {
            version: OFFSET_VERSION,
            clock_type,
            pstate: 0,
            offset_mhz,
            min_mhz: 0,
            max_mhz: 0,
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}

unsafe fn symbol<T>(library: *mut c_void, name: &[u8]) -> Result<T, String> {
    let ptr = unsafe { GetProcAddress(library, name.as_ptr()) };
    if ptr.is_null() {
        Err(format!(
            "NVML 缺少符号 {}",
            String::from_utf8_lossy(&name[..name.len().saturating_sub(1)])
        ))
    } else {
        Ok(unsafe { std::mem::transmute_copy(&ptr) })
    }
}

pub struct Nvml {
    library: *mut c_void,
    device: *mut c_void,
    shutdown: Shutdown,
    get_offsets: GetOffsets,
    set_offsets: SetOffsets,
    error_string: ErrorString,
}

impl Nvml {
    pub fn open() -> Result<Self, String> {
        let wide: Vec<u16> = "nvml.dll\0".encode_utf16().collect();
        let library = unsafe { LoadLibraryW(wide.as_ptr()) };
        if library.is_null() {
            return Err("未检测到 NVIDIA 驱动接口 nvml.dll（仅支持 NVIDIA 独显）".into());
        }
        let opened = (|| -> Result<Self, String> {
            // SAFETY: all pointers come from the loaded NVIDIA library and the
            // signatures mirror the public NVML C ABI.
            unsafe {
                let init: Init = symbol(library, b"nvmlInit_v2\0")?;
                let shutdown: Shutdown = symbol(library, b"nvmlShutdown\0")?;
                let get_handle: GetHandle = symbol(library, b"nvmlDeviceGetHandleByIndex_v2\0")?;
                let get_offsets: GetOffsets = symbol(library, b"nvmlDeviceGetClockOffsets\0")?;
                let set_offsets: SetOffsets = symbol(library, b"nvmlDeviceSetClockOffsets\0")?;
                let error_string: ErrorString = symbol(library, b"nvmlErrorString\0")?;
                let status = init();
                if status != NVML_SUCCESS {
                    return Err(format!(
                        "NVML 初始化失败（{}）：{}",
                        status,
                        error_text(error_string, status)
                    ));
                }
                let mut device = std::ptr::null_mut();
                let status = get_handle(0, &mut device);
                if status != NVML_SUCCESS || device.is_null() {
                    let _ = shutdown();
                    return Err(format!(
                        "NVML 未找到可调频的 NVIDIA 设备（{}）：{}",
                        status,
                        error_text(error_string, status)
                    ));
                }
                Ok(Self {
                    library,
                    device,
                    shutdown,
                    get_offsets,
                    set_offsets,
                    error_string,
                })
            }
        })();
        if opened.is_err() {
            unsafe {
                let _ = FreeLibrary(library);
            }
        }
        opened
    }

    fn status_error(&self, operation: &str, status: i32) -> String {
        let text = unsafe { error_text(self.error_string, status) };
        format!("{operation}（NVML {status}: {text}）")
    }

    fn get_one(&self, clock_type: i32) -> Result<i32, String> {
        let mut offset = ClockOffset::request(clock_type, 0);
        let status = unsafe { (self.get_offsets)(self.device, &mut offset) };
        if status != NVML_SUCCESS {
            return Err(self.status_error("读取 GPU 频率偏移", status));
        }
        Ok(offset.offset_mhz)
    }

    fn set_one(&self, clock_type: i32, offset_mhz: i32) -> Result<(), String> {
        let offset = ClockOffset::request(clock_type, offset_mhz);
        let status = unsafe { (self.set_offsets)(self.device, &offset) };
        if status != NVML_SUCCESS {
            return Err(self.status_error("写入 GPU 频率偏移", status));
        }
        Ok(())
    }

    pub fn read(&self) -> Result<GpuOffsets, String> {
        Ok(GpuOffsets {
            core_mhz: self.get_one(CLOCK_GRAPHICS)?,
            mem_mhz: self.get_one(CLOCK_MEMORY)?,
        })
    }

    /// Apply offsets transactionally and require an exact driver readback.
    pub fn write(&self, desired: GpuOffsets) -> Result<GpuOffsets, String> {
        if !(GPU_CORE_MIN_MHZ..=GPU_CORE_MAX_MHZ).contains(&desired.core_mhz)
            || !(GPU_MEM_MIN_MHZ..=GPU_MEM_MAX_MHZ).contains(&desired.mem_mhz)
        {
            return Err(format!(
                "GPU 偏移超出安全范围：核心 {GPU_CORE_MIN_MHZ}..={GPU_CORE_MAX_MHZ} MHz，显存 {GPU_MEM_MIN_MHZ}..={GPU_MEM_MAX_MHZ} MHz"
            ));
        }
        let previous = self.read()?;
        if previous.core_mhz != desired.core_mhz {
            self.set_one(CLOCK_GRAPHICS, desired.core_mhz)?;
        }
        if previous.mem_mhz != desired.mem_mhz {
            if let Err(error) = self.set_one(CLOCK_MEMORY, desired.mem_mhz) {
                if previous.core_mhz != desired.core_mhz {
                    let _ = self.set_one(CLOCK_GRAPHICS, previous.core_mhz);
                }
                return Err(error);
            }
        }
        let actual = self.read()?;
        if actual != desired {
            let _ = self.write_raw(previous);
            return Err(format!(
                "驱动回读不一致：请求核心 {:+#} / 显存 {:+#} MHz，实际 {:+#} / {:+#} MHz，已尝试恢复",
                desired.core_mhz, desired.mem_mhz, actual.core_mhz, actual.mem_mhz
            ));
        }
        Ok(actual)
    }

    fn write_raw(&self, desired: GpuOffsets) -> Result<(), String> {
        self.set_one(CLOCK_GRAPHICS, desired.core_mhz)?;
        self.set_one(CLOCK_MEMORY, desired.mem_mhz)
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
            let _ = FreeLibrary(self.library);
        }
    }
}

unsafe fn error_text(function: ErrorString, status: i32) -> String {
    let pointer = unsafe { function(status) };
    if pointer.is_null() {
        "未知错误".into()
    } else {
        unsafe { CStr::from_ptr(pointer) }
            .to_string_lossy()
            .into_owned()
    }
}
