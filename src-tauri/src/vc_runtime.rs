//! The PC's Visual C++ runtime, for libraries that use it.
//!
//! MoonLens itself carries its C/C++ runtime (static linking, see
//! `src-tauri/.cargo/config.toml`), but ONNX Runtime is a downloaded DLL
//! that imports `MSVCP140.dll` from the PC. Built with MSVC 17.10 or
//! later, it needs runtime 14.40 or later: with an older one (left by
//! other software) the first `std::mutex` lock is an access violation
//! inside MSVCP140.dll and the process ends. [`check`] looks before
//! ONNX Runtime is loaded; OCR then stays on its built-in engine and the
//! user is told how to update the runtime.

/// Oldest runtime (file version major.minor) that the libraries built
/// with current MSVC accept.
pub const MIN_VERSION: (u16, u16) = (14, 40);

/// `VS_FIXEDFILEINFO` signature in a version resource.
const FIXED_INFO_SIGNATURE: u32 = 0xFEEF_04BD;

/// File version (major, minor, build, revision) from the bytes of a
/// version resource (`RT_VERSION`).
pub fn fixed_file_version(resource: &[u8]) -> Option<(u16, u16, u16, u16)> {
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(
            resource.get(at..at + 4)?.try_into().ok()?,
        ))
    };
    // The fixed block is DWORD-aligned inside the resource.
    let at = (0..resource.len().saturating_sub(16))
        .step_by(4)
        .find(|&i| word(i) == Some(FIXED_INFO_SIGNATURE))?;
    let ms = word(at + 8)?;
    let ls = word(at + 12)?;
    Some(((ms >> 16) as u16, ms as u16, (ls >> 16) as u16, ls as u16))
}

pub fn too_old(version: (u16, u16, u16, u16)) -> bool {
    (version.0, version.1) < MIN_VERSION
}

#[cfg(windows)]
const NOTICE_ID: &str = "vc-runtime-outdated";

/// The PC's `MSVCP140.dll` version, or why it is unknown (diagnostics
/// export). `None` off Windows.
pub fn describe() -> Option<String> {
    #[cfg(windows)]
    {
        Some(match platform::msvcp_version() {
            Ok(v) => format!("{}.{}.{}.{}", v.0, v.1, v.2, v.3),
            Err(e) => e,
        })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Whether the runtime ONNX Runtime would use is recent enough. `Err`:
/// it is missing or too old (logged and shown as a notice); do not load
/// ONNX Runtime.
#[cfg(windows)]
pub fn check() -> Result<(), String> {
    let found = platform::msvcp_version();
    let problem = match found {
        Ok(v) if !too_old(v) => return Ok(()),
        Ok(v) => format!(
            "MSVCP140.dll {}.{}.{}.{} is older than {}.{}",
            v.0, v.1, v.2, v.3, MIN_VERSION.0, MIN_VERSION.1
        ),
        Err(e) => e,
    };
    tracing::warn!("Visual C++ runtime: {problem}; ONNX Runtime not loaded");
    crate::notices::push(NOTICE_ID, crate::tr!("vc-runtime:outdated"), None);
    Err(problem)
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;

    extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn FindResourceW(module: *mut c_void, name: *const u16, kind: *const u16) -> *mut c_void;
        fn LoadResource(module: *mut c_void, res: *mut c_void) -> *mut c_void;
        fn LockResource(data: *mut c_void) -> *const c_void;
        fn SizeofResource(module: *mut c_void, res: *mut c_void) -> u32;
    }

    /// `MAKEINTRESOURCE(1)` / `RT_VERSION`.
    const VS_VERSION_INFO: usize = 1;
    const RT_VERSION: usize = 16;

    /// Version of the `MSVCP140.dll` this process resolves by name (the
    /// one ONNX Runtime will get). Loading it runs no code of concern:
    /// only code built against a newer runtime fails with it.
    pub fn msvcp_version() -> Result<(u16, u16, u16, u16), String> {
        let name: Vec<u16> = "msvcp140.dll\0".encode_utf16().collect();
        // SAFETY: NUL-terminated name; the module stays loaded (ONNX
        // Runtime would load it anyway), so the resource pointer below
        // stays valid while it is read.
        unsafe {
            let module = LoadLibraryW(name.as_ptr());
            if module.is_null() {
                return Err("MSVCP140.dll not found".into());
            }
            let res = FindResourceW(
                module,
                VS_VERSION_INFO as *const u16,
                RT_VERSION as *const u16,
            );
            if res.is_null() {
                return Err("MSVCP140.dll has no version".into());
            }
            let size = SizeofResource(module, res) as usize;
            let data = LockResource(LoadResource(module, res)) as *const u8;
            if data.is_null() || size == 0 {
                return Err("MSVCP140.dll version unreadable".into());
            }
            let bytes = std::slice::from_raw_parts(data, size);
            super::fixed_file_version(bytes).ok_or_else(|| "MSVCP140.dll version unreadable".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A version resource: header words, then VS_FIXEDFILEINFO.
    fn resource(ms: u32, ls: u32) -> Vec<u8> {
        let mut b = vec![0u8; 40]; // length, value length, type, "VS_VERSION_INFO" ...
        for w in [FIXED_INFO_SIGNATURE, 0x0001_0000, ms, ls, ms, ls] {
            b.extend_from_slice(&w.to_le_bytes());
        }
        b.extend_from_slice(&[0u8; 28]);
        b
    }

    #[test]
    fn the_file_version_is_read_from_the_fixed_block() {
        let v = fixed_file_version(&resource((14 << 16) | 29, 30133 << 16));
        assert_eq!(v, Some((14, 29, 30133, 0)));
        assert_eq!(fixed_file_version(&[0u8; 64]), None);
        assert_eq!(fixed_file_version(&[]), None);
    }

    #[test]
    fn runtimes_before_14_40_are_too_old() {
        assert!(too_old((14, 29, 30133, 0)));
        assert!(too_old((14, 34, 31931, 0)));
        assert!(!too_old((14, 40, 33807, 0)));
        assert!(!too_old((14, 52, 37029, 0)));
    }
}
