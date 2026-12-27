//! The job object holding a run's processes: the one it starts and everything that one starts. Stop ends them all at
//! once. A job ends its processes when its last handle closes, so a crash of the app ends every run in progress too.

use std::io;

/// A run's processes, held together so they can be ended as one.
#[cfg(windows)]
pub struct ProcessTree {
    job: std::os::windows::io::OwnedHandle,
}

#[cfg(windows)]
impl ProcessTree {
    /// A new, empty job that ends its processes when it closes.
    pub fn new() -> io::Result<Self> {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use std::ptr;

        use windows_sys::Win32::System::JobObjects::CreateJobObjectW;

        // SAFETY: null attributes and name are allowed: a default, unnamed job.
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `handle` is a new, valid handle that nothing else owns.
        let tree = Self {
            job: unsafe { OwnedHandle::from_raw_handle(handle) },
        };
        tree.set_end_on_close(true)?;
        Ok(tree)
    }

    /// Puts the process `process_id` in the job. What it starts from then on joins the job too.
    pub fn add(&self, process_id: u32) -> io::Result<()> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };

        // SAFETY: a plain call; the result is checked below.
        let handle = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, process_id) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new handle that nothing else owns; closed when this drops.
        let process = unsafe { OwnedHandle::from_raw_handle(handle) };
        // SAFETY: both handles are open for the call.
        if unsafe { AssignProcessToJobObject(self.job.as_raw_handle(), process.as_raw_handle()) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Ends every process in the job.
    pub fn end(&self) {
        use std::os::windows::io::AsRawHandle;

        use windows_sys::Win32::System::JobObjects::TerminateJobObject;

        // SAFETY: `job` is open until this is dropped. Ending an empty job does nothing.
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
    }

    /// Lets the processes still in the job outlive it: once a run's own process has ended by itself, what it started
    /// in the background (an app a script opened) is the user's, and closing the run's tab must not end it.
    pub fn release(&self) {
        // Best effort: if Windows refuses, closing the job ends them, as it would have without this.
        let _ = self.set_end_on_close(false);
    }

    fn set_end_on_close(&self, end_on_close: bool) -> io::Result<()> {
        use std::mem;
        use std::os::windows::io::AsRawHandle;

        use windows_sys::Win32::System::JobObjects::{
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };

        // SAFETY: the struct is plain data, for which all zeros is a valid value.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { mem::zeroed() };
        if end_on_close {
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        // SAFETY: the pointer and size describe `limits`, which outlives the call.
        let set = unsafe {
            SetInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Whether one of the processes is blocked reading its console: one of its threads is held in the system call that
    /// console reads go through. A read of a pipe goes through another, so a program waiting for one it started isn't
    /// taken for one waiting for the user. A process this app may not look into (an administrator's) counts as not
    /// reading.
    pub fn reads_console(&self) -> bool {
        let Some(console_call) = *CONSOLE_CALL else {
            return false;
        };
        let processes = self.process_ids();
        !processes.is_empty()
            && threads_of(&processes)
                .into_iter()
                .any(|thread_id| held_in(thread_id) == Some(console_call))
    }

    /// How many processes are in the job now.
    pub fn process_count(&self) -> usize {
        self.process_ids().len()
    }

    /// The processes in the job, or as many as fit: far more than a script starts.
    fn process_ids(&self) -> Vec<u32> {
        use std::mem;
        use std::os::windows::io::AsRawHandle;
        use std::ptr;

        use windows_sys::Win32::System::JobObjects::{
            JobObjectBasicProcessIdList, QueryInformationJobObject,
        };

        const MOST_PROCESSES: usize = 1024;

        /// `JOBOBJECT_BASIC_PROCESS_ID_LIST`, with room for its list.
        #[repr(C)]
        struct ProcessIds {
            assigned: u32,
            listed: u32,
            ids: [usize; MOST_PROCESSES],
        }

        let mut list = ProcessIds {
            assigned: 0,
            listed: 0,
            ids: [0; MOST_PROCESSES],
        };
        // SAFETY: the pointer and size describe `list`, which is laid out as Windows' own struct and outlives the call.
        // With too many processes the call fails, having filled what fits.
        unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicProcessIdList,
                (&raw mut list).cast(),
                mem::size_of::<ProcessIds>() as u32,
                ptr::null_mut(),
            )
        };
        list.ids
            .iter()
            .take(list.listed as usize)
            .filter_map(|&id| u32::try_from(id).ok())
            .collect()
    }

    /// How many processes of the job are still running.
    #[cfg(test)]
    pub fn active_processes(&self) -> u32 {
        use std::mem;
        use std::os::windows::io::AsRawHandle;
        use std::ptr;

        use windows_sys::Win32::System::JobObjects::{
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
            QueryInformationJobObject,
        };

        // SAFETY: plain data, for which all zeros is a valid value.
        let mut accounting: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { mem::zeroed() };
        // SAFETY: the pointer and size describe `accounting`, which outlives the call.
        let read = unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut accounting).cast(),
                mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                ptr::null_mut(),
            )
        };
        assert_ne!(read, 0, "the job's accounting can be read");
        accounting.ActiveProcesses
    }
}

/// The number of the system call console reads go through (`NtDeviceIoControlFile`), which changes between versions of
/// Windows: read from the start of the function that makes it. None when it doesn't start as expected.
#[cfg(windows)]
static CONSOLE_CALL: std::sync::LazyLock<Option<u16>> = std::sync::LazyLock::new(|| {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::{s, w};

    if !cfg!(target_arch = "x86_64") {
        return None;
    }
    // SAFETY: ntdll is loaded in every process, for its whole life; both names end with a nul.
    let function = unsafe {
        GetProcAddress(
            GetModuleHandleW(w!("ntdll.dll")),
            s!("NtDeviceIoControlFile"),
        )
    }?;
    // SAFETY: the function's code is readable, and longer than this.
    let code = unsafe { *(function as *const [u8; 8]) };
    // mov r10, rcx; mov eax, <number>
    match code {
        [0x4c, 0x8b, 0xd1, 0xb8, low, high, 0, 0] => Some(u16::from_le_bytes([low, high])),
        _ => None,
    }
});

/// The threads of `processes` and of what they started, which isn't always in their job: Windows starts an app from the
/// Store (its Python, for one) outside it.
#[cfg(windows)]
fn threads_of(processes: &[u32]) -> Vec<u32> {
    use std::mem;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };

    // SAFETY: a plain call; the result is checked below.
    let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS | TH32CS_SNAPTHREAD, 0) };
    if handle == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    // SAFETY: a new handle that nothing else owns; closed when this drops.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(handle) };

    // SAFETY: plain data, for which all zeros is a valid value.
    let mut process: PROCESSENTRY32W = unsafe { mem::zeroed() };
    process.dwSize = mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut parents = Vec::new();
    // SAFETY: the snapshot is open and `process` says its own size, here and below.
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &raw mut process) };
    while more != 0 {
        parents.push((process.th32ProcessID, process.th32ParentProcessID));
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &raw mut process) };
    }
    let mut processes = processes.to_vec();
    let mut looked_at = 0;
    while let Some(&parent) = processes.get(looked_at) {
        for &(child, its_parent) in &parents {
            if its_parent == parent && !processes.contains(&child) {
                processes.push(child);
            }
        }
        looked_at += 1;
    }

    // SAFETY: plain data, for which all zeros is a valid value.
    let mut thread: THREADENTRY32 = unsafe { mem::zeroed() };
    thread.dwSize = mem::size_of::<THREADENTRY32>() as u32;
    let mut found = Vec::new();
    // SAFETY: the snapshot is open and `thread` says its own size, here and below.
    let mut more = unsafe { Thread32First(snapshot.as_raw_handle(), &raw mut thread) };
    while more != 0 {
        if processes.contains(&thread.th32OwnerProcessID) {
            found.push(thread.th32ThreadID);
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot.as_raw_handle(), &raw mut thread) };
    }
    found
}

/// The number of the system call a thread is held in; none when it isn't in one, or can't be looked into.
#[cfg(windows)]
fn held_in(thread_id: u32) -> Option<u16> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr;

    use windows_sys::Wdk::System::Threading::NtQueryInformationThread;
    use windows_sys::Win32::System::Threading::{
        OpenThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION,
    };

    /// `ThreadLastSystemCall`, which windows-sys doesn't name.
    const LAST_SYSTEM_CALL: i32 = 21;

    /// `THREAD_LAST_SYSCALL_INFORMATION`. Windows takes it with or without its last field, depending on its version.
    #[repr(C)]
    #[derive(Default)]
    struct LastSystemCall {
        first_argument: usize,
        number: u16,
        wait_time: u64,
    }
    const SIZES: [u32; 2] = [24, 16];

    // SAFETY: a plain call; the result is checked below.
    let handle = unsafe { OpenThread(THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, thread_id) };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a new handle that nothing else owns; closed when this drops.
    let thread = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut call = LastSystemCall::default();
    SIZES
        .into_iter()
        .any(|size| {
            // SAFETY: `call` holds at least `size` bytes and outlives the call.
            let status = unsafe {
                NtQueryInformationThread(
                    thread.as_raw_handle(),
                    LAST_SYSTEM_CALL,
                    (&raw mut call).cast(),
                    size,
                    ptr::null_mut(),
                )
            };
            status == 0
        })
        .then_some(call.number)
}

/// Elsewhere than Windows, runs are not grouped: only the started process is ended, by the pseudo-terminal closing.
#[cfg(not(windows))]
pub struct ProcessTree;

#[cfg(not(windows))]
impl ProcessTree {
    pub fn new() -> io::Result<Self> {
        Ok(Self)
    }

    pub fn add(&self, _process_id: u32) -> io::Result<()> {
        Ok(())
    }

    pub fn end(&self) {}

    pub fn release(&self) {}

    pub fn reads_console(&self) -> bool {
        false
    }

    pub fn process_count(&self) -> usize {
        1
    }
}
