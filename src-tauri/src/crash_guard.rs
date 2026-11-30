//! The last line of defence against a silent crash.
//!
//! Native code (llama.cpp, whisper.cpp, ONNX Runtime, GPU drivers) can
//! end the process in ways Rust cannot catch: an access violation, an
//! illegal instruction, `abort()`. Without help the window just
//! vanishes. [`install`] hooks those ends: the handler records what
//! happened (log line plus [`CRASH_FILE`]) and starts this executable
//! again with [`REPORT_FLAG`], and that second process shows a dialog
//! with the cause and what the user can do about it ([`report_main`]).
//! The next start also lists the crash on the home screen
//! ([`notice_previous`]).
//!
//! The handler runs in a damaged process, so it does as little as it
//! can; the dialog is very likely, not guaranteed.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::i18n::Text;

/// `<exe> --crash-report <kind> <detail>`: show the crash dialog and exit.
pub const REPORT_FLAG: &str = "--crash-report";

/// Written next to the log: what the last crash was (read and removed
/// at the next start).
pub const CRASH_FILE: &str = "last-crash.txt";

const NOTICE_ID: &str = "previous-crash";

/// What the user can do about a crash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The PC's Visual C++ runtime (MSVCP140 / VCRUNTIME140) is too old
    /// for a library that uses it.
    VcRuntime,
    /// A GPU driver (Vulkan, Direct3D / DirectML) failed.
    GpuDriver,
    /// An instruction this CPU does not have.
    Cpu,
    Unknown,
}

impl Cause {
    pub fn id(self) -> &'static str {
        match self {
            Cause::VcRuntime => "vc_runtime",
            Cause::GpuDriver => "gpu_driver",
            Cause::Cpu => "cpu",
            Cause::Unknown => "unknown",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "vc_runtime" => Cause::VcRuntime,
            "gpu_driver" => Cause::GpuDriver,
            "cpu" => Cause::Cpu,
            _ => Cause::Unknown,
        }
    }

    /// What to do, as a key of the language files.
    pub fn advice(self) -> Text {
        match self {
            Cause::VcRuntime => Text::new("crash:advice_vc_runtime"),
            Cause::GpuDriver => Text::new("crash:advice_gpu_driver"),
            Cause::Cpu => Text::new("crash:advice_cpu"),
            Cause::Unknown => Text::new("crash:advice_unknown"),
        }
    }
}

/// Windows exception code for an illegal instruction.
const STATUS_ILLEGAL_INSTRUCTION: u32 = 0xC000_001D;

/// GPU driver and graphics runtime libraries (lower case, no extension
/// needed to match): Vulkan loader and ICDs, Direct3D 12 / DirectML,
/// and the vendors' user-mode drivers.
const GPU_MODULES: &[&str] = &[
    "vulkan-1",
    "libvulkan",
    "directml",
    "d3d12",
    "dxgi",
    "nvoglv",
    "nvwgf2um",
    "nvd3dum",
    "nvvk",
    "nvcuda",
    "libnvidia",
    "amdvlk",
    "amdxc",
    "atiumd",
    "aticfx",
    "igvk",
    "igd10",
    "igd12",
    "igc64",
    "igdumd",
    "libvulkan_",
    "radv",
    "intel_icd",
];

/// Classify a crash from the module it happened in (file name, any
/// case) and, on Windows, the exception code (0 when not known).
pub fn classify(module: &str, code: u32) -> Cause {
    let name = module
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(module)
        .to_ascii_lowercase();
    if name.starts_with("msvcp140") || name.starts_with("vcruntime140") {
        Cause::VcRuntime
    } else if GPU_MODULES.iter().any(|m| name.starts_with(m)) {
        Cause::GpuDriver
    } else if code == STATUS_ILLEGAL_INSTRUCTION {
        Cause::Cpu
    } else {
        Cause::Unknown
    }
}

/// The crash file's text: `cause`, then a line with the details.
fn record_text(cause: Cause, detail: &str) -> String {
    format!("{}\n{}\n", cause.id(), detail)
}

fn parse_record(text: &str) -> Option<(Cause, String)> {
    let mut lines = text.lines();
    let cause = Cause::from_id(lines.next()?.trim());
    Some((cause, lines.next().unwrap_or("").trim().to_string()))
}

struct Paths {
    exe: PathBuf,
    crash_file: Option<PathBuf>,
}

static PATHS: OnceLock<Paths> = OnceLock::new();

/// Hook native crashes. Call once, early in `run()`, after logging.
pub fn install(log_dir: Option<&Path>) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let paths = PATHS.get_or_init(|| Paths {
        exe,
        crash_file: log_dir.map(|d| d.join(CRASH_FILE)),
    });
    platform::install(paths);
}

/// After a crash: write the record and start the dialog process.
/// `detail` is free text for the log and the dialog.
pub(crate) fn on_crash(cause: Cause, detail: &str) {
    let Some(paths) = PATHS.get() else {
        return;
    };
    tracing::error!("crash: {detail} ({})", cause.id());
    if let Some(file) = &paths.crash_file {
        let _ = std::fs::write(file, record_text(cause, detail));
    }
    let _ = std::process::Command::new(&paths.exe)
        .arg(REPORT_FLAG)
        .arg(cause.id())
        .arg(detail)
        .spawn();
}

/// `<exe> --crash-report <kind> <detail>`: the dialog process. Returns
/// whether the arguments asked for it (then the caller exits).
pub fn report_main() -> bool {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|a| a == REPORT_FLAG) else {
        return false;
    };
    let cause = Cause::from_id(args.get(at + 1).map_or("", String::as_str));
    let detail = args.get(at + 2).cloned().unwrap_or_default();
    use crate::settings::SettingsStore;
    crate::i18n::apply(&SettingsStore::peek_ui_language_in(
        SettingsStore::default_config_dir().as_deref(),
    ));
    let log_dir = crate::log_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    let body = crate::tr!(
        "crash:dialog_body",
        advice = cause.advice().get(),
        detail = detail,
        logs = log_dir
    );
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(crate::i18n::text("crash:dialog_title"))
        .set_description(body)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
    true
}

/// At start-up: a crash record left by the previous run becomes a
/// notice on the home screen (once).
pub fn notice_previous() {
    let Some(file) = crate::log_dir().map(|d| d.join(CRASH_FILE)) else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(&file) else {
        return;
    };
    let _ = std::fs::remove_file(&file);
    if let Some((cause, detail)) = parse_record(&text) {
        crate::notices::push(
            NOTICE_ID,
            crate::tr!(
                "crash:previous_run_ended",
                advice = cause.advice().get(),
                detail = detail
            ),
            None,
        );
    }
}

#[cfg(windows)]
mod platform {
    //! Unhandled SEH exceptions (access violation, illegal instruction,
    //! ...) and `abort()` (SIGABRT from the C runtime, e.g. an uncaught
    //! C++ exception).

    use std::ffi::c_void;

    use super::{classify, on_crash, Paths};

    #[repr(C)]
    struct ExceptionRecord {
        code: u32,
        flags: u32,
        record: *mut ExceptionRecord,
        address: *mut c_void,
        parameters: u32,
        information: [usize; 15],
    }

    #[repr(C)]
    struct ExceptionPointers {
        record: *mut ExceptionRecord,
        context: *mut c_void,
    }

    type Filter = unsafe extern "system" fn(*const ExceptionPointers) -> i32;

    extern "system" {
        fn SetUnhandledExceptionFilter(filter: Option<Filter>) -> Option<Filter>;
        fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut *mut c_void) -> i32;
        fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, size: u32) -> u32;
    }

    extern "C" {
        fn signal(sig: i32, handler: usize) -> usize;
    }

    const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;
    const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x2;
    const EXCEPTION_EXECUTE_HANDLER: i32 = 1;
    const SIGABRT: i32 = 22;
    /// Debugger breakpoints and the like are not crashes of interest.
    const EXCEPTION_BREAKPOINT: u32 = 0x8000_0003;

    pub fn install(_paths: &Paths) {
        // SAFETY: plain Win32 / CRT registration calls with handlers
        // that live for the whole process.
        unsafe {
            SetUnhandledExceptionFilter(Some(filter));
            signal(SIGABRT, on_abort as *const () as usize);
        }
    }

    /// File name of the module that contains `address` ("" if none).
    fn module_at(address: *const c_void) -> String {
        let mut module = std::ptr::null_mut();
        // SAFETY: `module` is a valid out pointer; with FROM_ADDRESS the
        // name argument is read as an address, never dereferenced as text.
        let found = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                address as *const u16,
                &mut module,
            )
        };
        if found == 0 {
            return String::new();
        }
        let mut buf = [0u16; 520];
        // SAFETY: `buf` holds `buf.len()` u16s.
        let n = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
        let path = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
        path.rsplit('\\').next().unwrap_or(&path).to_string()
    }

    unsafe extern "system" fn filter(info: *const ExceptionPointers) -> i32 {
        let record = info.as_ref().and_then(|i| i.record.as_ref());
        let (code, address) = record.map_or((0, std::ptr::null_mut()), |r| (r.code, r.address));
        if code == EXCEPTION_BREAKPOINT {
            return 0;
        }
        let module = module_at(address);
        let detail = format!(
            "0x{code:08X} {}",
            if module.is_empty() {
                "?"
            } else {
                module.as_str()
            }
        );
        on_crash(classify(&module, code), &detail);
        EXCEPTION_EXECUTE_HANDLER
    }

    extern "C" fn on_abort(_sig: i32) {
        on_crash(super::Cause::Unknown, "abort");
    }
}

#[cfg(unix)]
mod platform {
    //! Fatal signals. The handler is reset to the default before it runs
    //! (SA_RESETHAND), so once it returns the signal ends the process
    //! as before.

    use super::{on_crash, Cause, Paths};

    const SIGNALS: &[(i32, &str)] = &[
        (libc::SIGSEGV, "SIGSEGV"),
        (libc::SIGBUS, "SIGBUS"),
        (libc::SIGILL, "SIGILL"),
        (libc::SIGFPE, "SIGFPE"),
        (libc::SIGABRT, "SIGABRT"),
    ];

    pub fn install(_paths: &Paths) {
        for &(sig, _) in SIGNALS {
            // SAFETY: a zeroed sigaction with our handler; the handler
            // lives for the whole process.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = handler as *const () as usize;
                action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESETHAND;
                libc::sigemptyset(&mut action.sa_mask);
                libc::sigaction(sig, &action, std::ptr::null_mut());
            }
        }
    }

    extern "C" fn handler(sig: i32, _info: *mut libc::siginfo_t, _ctx: *mut libc::c_void) {
        let name = SIGNALS
            .iter()
            .find(|(s, _)| *s == sig)
            .map_or("signal", |(_, n)| n);
        let cause = if sig == libc::SIGILL {
            Cause::Cpu
        } else {
            Cause::Unknown
        };
        on_crash(cause, name);
    }
}

#[cfg(not(any(windows, unix)))]
mod platform {
    pub fn install(_paths: &super::Paths) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtime_library_points_to_the_vc_redistributable() {
        assert_eq!(classify("MSVCP140.dll", 0xC000_0005), Cause::VcRuntime);
        assert_eq!(
            classify(r"C:\Windows\System32\vcruntime140_1.dll", 0xC000_0005),
            Cause::VcRuntime
        );
    }

    #[test]
    fn graphics_driver_modules_point_to_the_gpu_driver() {
        for m in [
            "igvk64.dll",
            "nvoglv64.dll",
            "amdvlk64.dll",
            "vulkan-1.dll",
            "DirectML.dll",
            "/usr/lib/libvulkan_radeon.so",
        ] {
            assert_eq!(classify(m, 0xC000_0005), Cause::GpuDriver, "{m}");
        }
    }

    #[test]
    fn an_illegal_instruction_elsewhere_points_to_the_cpu() {
        assert_eq!(
            classify("MoonLens.exe", STATUS_ILLEGAL_INSTRUCTION),
            Cause::Cpu
        );
        assert_eq!(classify("MoonLens.exe", 0xC000_0005), Cause::Unknown);
    }

    #[test]
    fn the_record_round_trips() {
        let text = record_text(Cause::GpuDriver, "0xC0000005 igvk64.dll");
        assert_eq!(
            parse_record(&text),
            Some((Cause::GpuDriver, "0xC0000005 igvk64.dll".to_string()))
        );
        assert_eq!(
            parse_record("nonsense"),
            Some((Cause::Unknown, String::new()))
        );
    }
}
