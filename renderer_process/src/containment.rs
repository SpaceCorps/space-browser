//! Resource/lifetime containment, not a filesystem/network security sandbox.
#[cfg(windows)]
mod platform {
    use std::{io, mem::size_of, os::windows::io::AsRawHandle, process::Child};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
            JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
            TerminateJobObject,
        },
    };
    pub struct Job(HANDLE);
    impl Job {
        pub fn attach(child: &Child) -> io::Result<Self> {
            // SAFETY: null name/security => unnamed non-inheritable job handle; valid until Drop.
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(handle);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            limits.BasicLimitInformation.ActiveProcessLimit = 1;
            limits.ProcessMemoryLimit = 128 * 1024 * 1024;
            // SAFETY: pointer to initialized limit structure and exact size; live job handle.
            if unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: actual spawned Child owns a live process handle. Worker receives no input until assignment succeeds.
            if unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle().cast()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut observed = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            // SAFETY: query into a correctly sized local structure with live job and process handles.
            if unsafe {
                QueryInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&mut observed as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                    std::ptr::null_mut(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            let mut assigned = 0;
            if unsafe { IsProcessInJob(child.as_raw_handle().cast(), job.0, &mut assigned) } == 0
                || assigned == 0
                || observed.BasicLimitInformation.LimitFlags
                    & limits.BasicLimitInformation.LimitFlags
                    != limits.BasicLimitInformation.LimitFlags
                || observed.BasicLimitInformation.ActiveProcessLimit != 1
                || observed.ProcessMemoryLimit != 128 * 1024 * 1024
            {
                return Err(io::Error::other("job constraints not verified"));
            }
            Ok(job)
        }
        pub fn constrained(&self) -> bool {
            true
        }
        pub fn terminate(&self) {
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }
    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
#[cfg(not(windows))]
mod platform {
    use std::{io, process::Child};
    pub struct Job;
    impl Job {
        pub fn attach(_: &Child) -> io::Result<Self> {
            Ok(Self)
        }
        pub fn constrained(&self) -> bool {
            false
        }
        pub fn terminate(&self) {}
    }
}
pub use platform::Job;
