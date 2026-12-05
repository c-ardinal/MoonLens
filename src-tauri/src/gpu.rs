//! GPU support for the built-in llama.cpp engine.
//!
//! Windows and Linux builds include llama.cpp's Vulkan backend, which
//! runs on NVIDIA, AMD and Intel GPUs through the driver that is already
//! installed. macOS uses Metal.
//!
//! On Windows the Vulkan loader (`vulkan-1.dll`) ships with every GPU
//! driver, but a PC without one (a VM, a server, the basic display
//! adapter) does not have it. The executable therefore delay-loads it
//! (see `build.rs`), and the hook below turns a missing loader into a
//! Vulkan instance that reports no devices: llama.cpp then registers
//! no GPU backend and translates on the CPU instead of the process
//! failing to start.

/// Call before the llama.cpp backend (or whisper.cpp, which shares its
/// ggml) first initialises in this process. The GPUs are first listed
/// in a child process ([`probe`]): a GPU driver that crashes while it is
/// asked takes down that child only, and this process then leaves the
/// GPU backends out and runs on the CPU (not on macOS, see
/// [`probe`]'s `CHILD_PROBE`). On Windows it also keeps the
/// delay-load hook linked in (nothing else names it).
pub fn prepare() {
    #[cfg(all(windows, target_env = "msvc", feature = "local-llm"))]
    std::hint::black_box(&delay_load::__pfnDliFailureHook2);
    #[cfg(feature = "local-llm")]
    let _ = probe::result();
}

/// GPU devices llama.cpp can offload to, as "backend: description"
/// (empty when translation runs on the CPU only). Initialises the
/// backend registry on first use.
#[cfg(feature = "local-llm")]
pub fn offload_devices() -> Vec<String> {
    use llama_cpp_2::LlamaBackendDeviceType as T;
    if !crate::providers::translate_llama::cpu_supported() {
        return Vec::new();
    }
    prepare();
    llama_cpp_2::list_llama_ggml_backend_devices()
        .into_iter()
        .filter(|d| matches!(d.device_type, T::Gpu | T::IntegratedGpu))
        .map(|d| format!("{}: {}", d.backend, d.description))
        .collect()
}

#[cfg(not(feature = "local-llm"))]
pub fn offload_devices() -> Vec<String> {
    Vec::new()
}

/// Model parameters for a llama.cpp model with `gpu_layers` layers on
/// the GPU. Every llama.cpp model (translation, explain, and any added
/// later) is loaded through here, so where a model runs is decided in
/// one place.
///
/// With no layers on the GPU ("GPU off", or a model that does not fit),
/// the GPUs are left out of the model entirely. Otherwise llama.cpp keeps
/// them in the context's scheduler and still sends the prompt's matrix
/// products there, copying the CPU-side weights for every batch: the
/// prompt is then read about 30 times slower than on the CPU alone.
/// (whisper.cpp needs nothing here: without `use_gpu` it creates no GPU
/// backend at all.)
#[cfg(feature = "local-llm")]
pub fn llama_model_params(
    gpu_layers: u32,
) -> Result<llama_cpp_2::model::params::LlamaModelParams, llama_cpp_2::LlamaCppError> {
    let mp = llama_cpp_2::model::params::LlamaModelParams::default().with_n_gpu_layers(gpu_layers);
    if gpu_layers == 0 {
        mp.with_devices(&[])
    } else {
        Ok(mp)
    }
}

/// Free memory, in bytes, on the GPUs llama.cpp offloads to (it spreads
/// a model over all of them). `None`: no GPU, or the driver does not
/// report it.
#[cfg(feature = "local-llm")]
pub fn offload_memory_free() -> Option<u64> {
    use llama_cpp_2::LlamaBackendDeviceType as T;
    if !crate::providers::translate_llama::cpu_supported() {
        return None;
    }
    prepare();
    let free: u64 = llama_cpp_2::list_llama_ggml_backend_devices()
        .into_iter()
        .filter(|d| matches!(d.device_type, T::Gpu | T::IntegratedGpu))
        .map(|d| d.memory_free as u64)
        .sum();
    (free > 0).then_some(free)
}

#[cfg(not(feature = "local-llm"))]
pub fn offload_memory_free() -> Option<u64> {
    None
}

/// A GPU llama.cpp (and whisper.cpp, which shares its ggml) can run on.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GpuDevice {
    /// e.g. "NVIDIA GeForce RTX 4070".
    pub name: String,
    /// e.g. "Vulkan", "Metal", "CUDA".
    pub backend: String,
    /// Device memory in bytes (shared system memory for an integrated GPU).
    pub memory_total: u64,
    /// Integrated GPU: shares system RAM, usually far slower than a
    /// discrete card.
    pub integrated: bool,
}

/// GPUs the built-in engines can offload to, with their memory
/// (empty when inference runs on the CPU only).
#[cfg(feature = "local-llm")]
pub fn devices() -> Vec<GpuDevice> {
    // Listing initialises llama.cpp's CPU backend, built for x86-64-v3:
    // on an older CPU it would end the process with an illegal
    // instruction (the setup wizard reports the CPU instead).
    if !crate::providers::translate_llama::cpu_supported() {
        return Vec::new();
    }
    match probe::result() {
        probe::Outcome::Listed(gpus) => gpus.clone(),
        probe::Outcome::Crashed(_) => Vec::new(),
        probe::Outcome::Unavailable | probe::Outcome::InProcess => list_in_process(),
    }
}

/// [`devices`] asked of llama.cpp in this process.
#[cfg(feature = "local-llm")]
fn list_in_process() -> Vec<GpuDevice> {
    use llama_cpp_2::LlamaBackendDeviceType as T;
    #[cfg(all(windows, target_env = "msvc"))]
    std::hint::black_box(&delay_load::__pfnDliFailureHook2);
    llama_cpp_2::list_llama_ggml_backend_devices()
        .into_iter()
        .filter(|d| matches!(d.device_type, T::Gpu | T::IntegratedGpu))
        .map(|d| GpuDevice {
            name: d.description,
            backend: d.backend,
            memory_total: d.memory_total as u64,
            integrated: matches!(d.device_type, T::IntegratedGpu),
        })
        .collect()
}

#[cfg(not(feature = "local-llm"))]
pub fn devices() -> Vec<GpuDevice> {
    Vec::new()
}

/// Listing the GPUs in a child process (`<exe> --gpu-probe`), so that a
/// GPU driver that crashes while it is asked cannot take the app with
/// it.
#[cfg(feature = "local-llm")]
pub mod probe {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use super::GpuDevice;

    /// `<exe> --gpu-probe`: print the GPUs and exit.
    pub const FLAG: &str = "--gpu-probe";
    /// Prefix of the child's answer line (the GPU libraries may print
    /// their own lines too).
    const MARK: &str = "MOONLENS-GPUS:";
    /// A driver that hangs counts as failed.
    const TIMEOUT: Duration = Duration::from_secs(30);
    const NOTICE_ID: &str = "gpu-driver-failed";

    #[derive(Debug, Clone, PartialEq)]
    pub enum Outcome {
        Listed(Vec<GpuDevice>),
        /// The child crashed or hung (detail for the log): the GPU
        /// backends are left out of this process.
        Crashed(String),
        /// The child could not be started: listed in this process.
        Unavailable,
        /// No child on this platform ([`CHILD_PROBE`]): listed in this
        /// process.
        InProcess,
    }

    /// Whether the GPUs are listed in a child process. Not on macOS:
    /// Metal has no switch to leave it out of the app, so a failed child
    /// could not make the app safer, while the first listing on a Mac
    /// compiles Metal's shaders (69 s measured on an Intel Mac) and a
    /// child waiting for that would only double the work and time out.
    /// A crash while listing in the app still reaches the crash dialog
    /// ([`crate::crash_guard`]).
    const CHILD_PROBE: bool = !cfg!(target_os = "macos");

    /// The child's side. Returns whether the arguments asked for it
    /// (then the caller exits).
    pub fn child_main() -> bool {
        if !std::env::args().any(|a| a == FLAG) {
            return false;
        }
        let gpus = super::list_in_process();
        write_answer(&mut std::io::stdout().lock(), &gpus);
        true
    }

    /// Write the answer line. A failed write is ignored: the parent may
    /// have stopped reading (it timed out, or the app was closed while
    /// the GPU driver was still busy), and `println!` would then panic,
    /// which ends the child with an abort and a system crash report.
    fn write_answer(out: &mut impl std::io::Write, gpus: &[GpuDevice]) {
        let json = serde_json::to_string(gpus).unwrap_or_else(|_| "[]".into());
        let _ = writeln!(out, "{MARK}{json}").and_then(|()| out.flush());
    }

    /// Run the probe once per process (later calls return the first
    /// answer). On a crash the GPU backends are switched off for this
    /// process before anything initialises them, and the user is told.
    pub fn result() -> &'static Outcome {
        static RESULT: OnceLock<Outcome> = OnceLock::new();
        RESULT.get_or_init(|| {
            if !crate::providers::translate_llama::cpu_supported() {
                return Outcome::Listed(Vec::new());
            }
            if !CHILD_PROBE {
                return Outcome::InProcess;
            }
            let outcome = match std::env::current_exe() {
                Ok(exe) => {
                    let mut cmd = Command::new(exe);
                    cmd.arg(FLAG);
                    run(cmd, TIMEOUT)
                }
                Err(_) => Outcome::Unavailable,
            };
            match &outcome {
                Outcome::Listed(gpus) => tracing::info!("gpu probe: {} GPU(s)", gpus.len()),
                Outcome::Crashed(detail) => {
                    tracing::error!("gpu probe failed ({detail}); GPU backends switched off");
                    disable_gpu_backends();
                    crate::notices::push(
                        NOTICE_ID,
                        crate::tr!("gpu:driver_failed_running_on_cpu"),
                        None,
                    );
                }
                Outcome::Unavailable => tracing::warn!("gpu probe could not start"),
                Outcome::InProcess => {}
            }
            outcome
        })
    }

    /// Leave llama.cpp's GPU backends out of this process. Read when its
    /// backend registry initialises, which [`super::prepare`] precedes.
    /// Vulkan is skipped by ggml itself; CUDA then finds no device. Metal
    /// (macOS) has no such switch: there a crash still reaches the
    /// crash dialog ([`crate::crash_guard`]).
    fn disable_gpu_backends() {
        std::env::set_var("GGML_DISABLE_VULKAN", "1");
        std::env::set_var("CUDA_VISIBLE_DEVICES", "");
    }

    /// Run `cmd` (a probe child) and read its answer.
    pub fn run(mut cmd: Command, timeout: Duration) -> Outcome {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let Ok(mut child) = cmd.spawn() else {
            return Outcome::Unavailable;
        };
        let mut stdout = child.stdout.take();
        let reader = std::thread::spawn(move || {
            let mut out = String::new();
            if let Some(s) = stdout.as_mut() {
                let _ = s.read_to_string(&mut out);
            }
            out
        });
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if start.elapsed() < timeout => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Outcome::Crashed(format!("no answer in {} s", timeout.as_secs()));
                }
                Err(e) => return Outcome::Crashed(e.to_string()),
            }
        };
        let out = reader.join().unwrap_or_default();
        if !status.success() {
            return Outcome::Crashed(describe(&status));
        }
        out.lines()
            .find_map(|l| l.strip_prefix(MARK))
            .and_then(|json| serde_json::from_str(json).ok())
            .map_or_else(|| Outcome::Crashed("no answer".into()), Outcome::Listed)
    }

    /// Exit code (Windows: as the NTSTATUS it usually is) or signal.
    fn describe(status: &std::process::ExitStatus) -> String {
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            if let Some(sig) = status.signal() {
                return format!("signal {sig}");
            }
        }
        match status.code() {
            Some(code) => format!("exit 0x{:08X}", code as u32),
            None => "ended".into(),
        }
    }

    #[cfg(all(test, unix))]
    mod tests {
        use super::*;

        fn sh(script: &str) -> Command {
            let mut c = Command::new("sh");
            c.arg("-c").arg(script);
            c
        }

        #[test]
        fn the_answer_line_is_read_among_other_output() {
            let gpus = r#"[{"name":"GPU","backend":"Vulkan","memory_total":1,"integrated":true}]"#;
            let out = run(sh(&format!("echo noise; echo '{MARK}{gpus}'")), TIMEOUT);
            let Outcome::Listed(list) = out else {
                panic!("{out:?}")
            };
            assert_eq!(list.len(), 1);
            assert!(list[0].integrated);
        }

        #[test]
        fn a_crashing_child_is_reported_not_followed() {
            let out = run(sh("kill -SEGV $$"), TIMEOUT);
            assert!(
                matches!(out, Outcome::Crashed(ref d) if d.contains("signal")),
                "{out:?}"
            );
        }

        #[test]
        fn a_hanging_child_is_stopped() {
            let out = run(sh("sleep 10"), Duration::from_millis(200));
            assert!(
                matches!(out, Outcome::Crashed(ref d) if d.contains("no answer")),
                "{out:?}"
            );
        }

        /// A writer whose reader is gone, like a pipe the parent closed.
        struct ClosedPipe;
        impl std::io::Write for ClosedPipe {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
        }

        #[test]
        fn an_answer_nobody_reads_does_not_end_the_child() {
            write_answer(&mut ClosedPipe, &[]);
        }

        #[test]
        fn the_written_answer_is_what_the_parent_reads() {
            let gpus = vec![GpuDevice {
                name: "GPU".into(),
                backend: "Metal".into(),
                memory_total: 1,
                integrated: true,
            }];
            let mut out = Vec::new();
            write_answer(&mut out, &gpus);
            let line = String::from_utf8(out).unwrap();
            let json = line.trim_end().strip_prefix(MARK).unwrap();
            assert_eq!(serde_json::from_str::<Vec<GpuDevice>>(json).unwrap(), gpus);
        }

        #[test]
        fn a_missing_program_falls_back_to_listing_here() {
            let out = run(Command::new("/nonexistent/moonlens"), TIMEOUT);
            assert_eq!(out, Outcome::Unavailable);
        }
    }
}

#[cfg(all(windows, target_env = "msvc", feature = "local-llm"))]
mod delay_load {
    //! Failure hook for the MSVC delay-load helper (`delayimp.lib`).
    //! Layouts follow `delayimp.h`.

    use std::ffi::{c_char, c_void, CStr};

    #[repr(C)]
    pub struct DelayLoadProc {
        import_by_name: i32,
        /// Union of the procedure name and its ordinal.
        name_or_ordinal: *const c_char,
    }

    #[repr(C)]
    pub struct DelayLoadInfo {
        cb: u32,
        pidd: *const c_void,
        pp_iat: *mut *mut c_void,
        dll: *const c_char,
        dlp: DelayLoadProc,
        hmod_cur: *mut c_void,
        pfn_cur: *mut c_void,
        last_error: u32,
    }

    const DLI_FAIL_LOAD_LIB: u32 = 3;
    const DLI_FAIL_GET_PROC: u32 = 4;

    pub type Hook = unsafe extern "system" fn(u32, *mut DelayLoadInfo) -> *mut c_void;

    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    }

    /// Stand-in for `vkGetInstanceProcAddr`: resolves nothing, so the
    /// Vulkan backend sees no Vulkan and declines to register.
    unsafe extern "system" fn no_vulkan_proc(
        _instance: *mut c_void,
        _name: *const c_char,
    ) -> *mut c_void {
        std::ptr::null_mut()
    }

    fn is_vulkan_loader(dll: *const c_char) -> bool {
        !dll.is_null()
            && unsafe { CStr::from_ptr(dll) }
                .to_bytes()
                .eq_ignore_ascii_case(b"vulkan-1.dll")
    }

    unsafe extern "system" fn on_failure(notify: u32, info: *mut DelayLoadInfo) -> *mut c_void {
        let Some(info) = info.as_ref() else {
            return std::ptr::null_mut();
        };
        if !is_vulkan_loader(info.dll) {
            return std::ptr::null_mut();
        }
        match notify {
            // Hand back our own module: its lookups fail too and come
            // back here as DLI_FAIL_GET_PROC.
            DLI_FAIL_LOAD_LIB => GetModuleHandleW(std::ptr::null()),
            DLI_FAIL_GET_PROC
                if info.dlp.import_by_name != 0
                    && !info.dlp.name_or_ordinal.is_null()
                    && CStr::from_ptr(info.dlp.name_or_ordinal).to_bytes()
                        == b"vkGetInstanceProcAddr" =>
            {
                tracing::info!("vulkan-1.dll not found; local models run on the CPU");
                no_vulkan_proc as *mut c_void
            }
            _ => std::ptr::null_mut(),
        }
    }

    /// Picked up by `delayimp.lib` in place of its default (none).
    #[no_mangle]
    #[used]
    #[allow(non_upper_case_globals)]
    pub static __pfnDliFailureHook2: Option<Hook> = Some(on_failure);
}

#[cfg(all(test, feature = "local-llm"))]
mod tests {
    /// The registry initialises whether or not a GPU (or, on Windows,
    /// the Vulkan loader) is present, and the CPU backend is always
    /// there to fall back to.
    #[test]
    fn backend_registry_initialises_with_or_without_a_gpu() {
        let gpus = super::offload_devices();
        eprintln!("offload devices: {gpus:?}");
        let all = llama_cpp_2::list_llama_ggml_backend_devices();
        assert!(
            all.iter()
                .any(|d| d.device_type == llama_cpp_2::LlamaBackendDeviceType::Cpu),
            "no CPU backend in {all:?}"
        );
    }
}
