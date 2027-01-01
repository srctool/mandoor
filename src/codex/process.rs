//! Own one process tree for each read-only run. Signal a PID from restored
//! history only if its start time still matches. Attach the Windows job before delivering the prompt.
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

/// When a process started, as the system reports it. A later process with the
/// same ID has another value. On Windows the job ends with its runtime, so no
/// process can be left to identify.
pub(super) fn birth(pid: u32) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
        let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: the output buffer matches the requested flavor and size.
        let read = unsafe {
            libc::proc_pidinfo(
                pid as libc::c_int,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if read != size {
            return None;
        }
        // SAFETY: the system filled the whole structure.
        let info = unsafe { info.assume_init() };
        Some(format!(
            "{}.{:06}",
            info.pbi_start_tvsec, info.pbi_start_tvusec
        ))
    }
    #[cfg(target_os = "linux")]
    {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The name in parentheses can itself contain spaces and parentheses.
        let ticks = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?;
        // Ticks count from the boot, so they repeat after the next one.
        let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
        Some(format!("{} {ticks}", boot.trim()))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        None
    }
}

/// End the process group a lost runtime left behind. Without proof that its
/// leader is the recorded process, nothing is signalled.
pub(super) fn stop_survivor(pid: u32, recorded: Option<&str>) -> bool {
    #[cfg(unix)]
    {
        let group = pid as libc::pid_t;
        if pid <= 1 || pid > i32::MAX as u32 || recorded.is_none() {
            return false;
        }
        // SAFETY: the leader of this group still is the process that Mandoor
        // started, and both calls take plain numbers.
        unsafe {
            birth(pid).as_deref() == recorded
                && libc::getpgid(group) == group
                && libc::kill(-group, libc::SIGKILL) == 0
        }
    }
    #[cfg(windows)]
    {
        let _ = (pid, recorded);
        false
    }
}

/// Query only. It never decides that a process may be signalled.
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn only_the_recorded_process_can_be_stopped_after_a_restart() {
        let mut command = Command::new("sleep");
        let mut owned = Owned::spawn(command.arg("30")).unwrap();
        let pid = owned.child.id();
        let recorded = birth(pid).unwrap();
        assert_eq!(birth(pid), Some(recorded.clone()));
        // Another process with this ID, an old journal, and a process that
        // does not lead its group are all left alone.
        assert!(!stop_survivor(pid, Some("1.000000")));
        assert!(!stop_survivor(pid, None));
        let mut member = Command::new("sleep").arg("30").spawn().unwrap();
        assert!(!stop_survivor(member.id(), birth(member.id()).as_deref()));
        assert!(member.try_wait().unwrap().is_none());
        member.kill().unwrap();
        member.wait().unwrap();
        assert!(owned.try_wait().unwrap().is_none());
        assert!(stop_survivor(pid, Some(&recorded)));
        assert!(!owned.child.wait().unwrap().success());
        assert!(!stop_survivor(pid, Some(&recorded)));
    }
}
