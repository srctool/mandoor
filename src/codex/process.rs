//! Own one process tree for each read-only run. Never signal a PID from
//! restored history. Attach the Windows job before delivering the prompt.
use std::{
    io,
    process::{Child, Command, ExitStatus},
};

pub(crate) struct Owned {
    pub child: Child,
    #[cfg(windows)]
    job: Job,
    exited: bool,
}

impl Owned {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        let job = Job::new()?;
        let child = command.spawn()?;
        #[cfg(windows)]
        if let Err(error) = job.attach(&child) {
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok(Self {
            child,
            #[cfg(windows)]
            job,
            exited: false,
        })
    }
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        self.exited = status.is_some();
        Ok(status)
    }
    pub fn stop(&mut self) -> io::Result<()> {
        if self.exited {
            return Ok(());
        }
        #[cfg(unix)]
        {
            // SAFETY: this child leads a separate process group and has not
            // been reaped. Its group ID cannot be reused by another process.
            let group = self.child.id() as libc::pid_t;
            if group <= 1 {
                return Err(io::Error::other("Invalid group"));
            }
            if unsafe { libc::kill(-group, libc::SIGKILL) } != 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() != Some(libc::ESRCH) {
                    return Err(err);
                }
            }
        }
        #[cfg(windows)]
        self.job.stop()?;
        self.child.wait()?;
        self.exited = true;
        Ok(())
    }
    pub fn empty(&self) -> bool {
        #[cfg(unix)]
        {
            gone(self.child.id())
        }
        #[cfg(windows)]
        self.job.empty()
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        if self.stop().is_err() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::JobObjects::*,
};

#[cfg(windows)]
struct Job(HANDLE);
#[cfg(windows)]
impl Job {
    fn new() -> io::Result<Self> {
        // SAFETY: unnamed non-inheritable job. The handle is closed by Drop.
        unsafe {
            let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(raw);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of_val(&info) as u32,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
    }
    fn attach(&self, child: &Child) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: both handles stay live throughout the call.
        if unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    fn stop(&self) -> io::Result<()> {
        // SAFETY: only our job handle is passed.
        if unsafe { TerminateJobObject(self.0, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    fn empty(&self) -> bool {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: the output buffer matches the requested information class.
        unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                std::mem::size_of_val(&info) as u32,
                std::ptr::null_mut(),
            ) != 0
                && info.ActiveProcesses == 0
        }
    }
}
#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: Job exclusively owns the non-null handle from CreateJobObjectW.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Query only. A recycled ID must never authorize a signal after a restart.
pub(super) fn gone(pid: u32) -> bool {
    if pid <= 1 || pid > i32::MAX as u32 {
        return false;
    }
    #[cfg(unix)]
    {
        // SAFETY: signal zero checks membership without signalling any process.
        unsafe {
            libc::kill(-(pid as libc::pid_t), 0) != 0
                && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::ERROR_INVALID_PARAMETER,
            System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        };
        // SAFETY: request query-only access. A live or inaccessible process
        // blocks release. Anonymous jobs terminate on runtime handle closure.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return io::Error::last_os_error().raw_os_error()
                    == Some(ERROR_INVALID_PARAMETER as i32);
            }
            CloseHandle(handle);
            false
        }
    }
}
