//! Containment for the installer: everything it starts can be killed at once
//! (specs/distribution/updates.md step 5). The only `unsafe` code of the
//! updater lives here: small system calls that `std` does not expose.

#[cfg(unix)]
mod imp {
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};

    unsafe extern "C" {
        fn setsid() -> i32;
        fn kill(pid: i32, signal: i32) -> i32;
    }
    const SIGKILL: i32 = 9;

    /// Detaches the supervisor from the agent's session and terminal, so
    /// closing the agent does not stop a running install.
    pub fn detach(command: &mut Command) {
        // SAFETY: setsid is async-signal-safe and touches no memory.
        unsafe {
            command.pre_exec(|| {
                setsid();
                Ok(())
            });
        }
    }

    pub struct Containment;

    impl Containment {
        pub fn enter() -> std::io::Result<Self> {
            Ok(Containment)
        }
        /// The child leads its own process group, which `kill` ends.
        pub fn prepare(&self, command: &mut Command) {
            command.process_group(0);
        }
        pub fn kill(&self, child: &mut Child) {
            // SAFETY: a plain system call. The child has not been waited for,
            // so its pid, and with it the group id, cannot have been reused.
            unsafe { kill(-(child.id() as i32), SIGKILL) };
            let _ = child.wait();
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimits {
        per_process_user_time: i64,
        per_job_user_time: i64,
        limit_flags: u32,
        min_working_set: usize,
        max_working_set: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimits {
        basic: BasicLimits,
        io: [u64; 6],
        process_memory: usize,
        job_memory: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, len: u32) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn TerminateJobObject(job: *mut c_void, code: u32) -> i32;
    }

    pub fn detach(command: &mut Command) {
        command.creation_flags(CREATE_NO_WINDOW);
    }

    /// A Job Object that holds this process and everything it starts. The
    /// handle is never closed: when the process ends, the system closes it and
    /// ends whatever is left in the job.
    pub struct Containment(*mut c_void);

    impl Containment {
        pub fn enter() -> std::io::Result<Self> {
            let limits = ExtendedLimits {
                basic: BasicLimits { limit_flags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, ..Default::default() },
                ..Default::default()
            };
            // SAFETY: the pointers are valid for each call, the size matches
            // the structure, and the handle is checked before use.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null()
                    || SetInformationJobObject(
                        job,
                        JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                        (&raw const limits).cast(),
                        size_of::<ExtendedLimits>() as u32,
                    ) == 0
                    || AssignProcessToJobObject(job, GetCurrentProcess()) == 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(Containment(job))
            }
        }
        pub fn prepare(&self, command: &mut Command) {
            command.creation_flags(CREATE_NO_WINDOW);
        }
        /// Ends the whole job, this supervisor included: `redvig mcp` reads
        /// the outcome from the launcher, so nothing is lost.
        pub fn kill(&self, _child: &mut Child) {
            // SAFETY: the handle is a valid job for the life of the process.
            unsafe { TerminateJobObject(self.0, 1) };
        }
    }
}

pub use imp::{Containment, detach};
