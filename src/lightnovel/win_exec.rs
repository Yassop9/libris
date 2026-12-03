//! Windows isolation for the LNReader engine, adapted from the old manager's `isolation_windows.py`
//! (raw Win32 calls, no extra dependency).
//!
//! AppContainer `Libris.LNReader` with the sole `internetClient` capability:
//!   - files: only what "ALL APPLICATION PACKAGES" may read (Windows, Program Files, and the engine/Node folders
//!     once they are granted read access) plus the work folder, which gets modify access for this container only;
//!     the user's personal folders are unreachable;
//!   - network: Internet only, Windows blocks loopback (so Libris itself) and the private network.
//!
//! Job Object: one process at most (no shell can be started), memory cap, no clipboard/desktop/system settings,
//! everything killed when the job closes or on timeout.
//!
//! Not testable on macOS: it is compiled for Windows and exercised in a Windows VM.
use super::isolation::{command_line, env_block, restricted_env, MEMORY_LIMIT};
use super::sandbox::{pump, Job};
use super::LnError;
use crate::platform::Canonical;
use std::ffi::c_void;
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};

type Handle = *mut c_void;
type Bool = i32;

const CONTAINER_NAME: &str = "Libris.LNReader";
const INTERNET_CLIENT: &str = "S-1-15-3-1";
const ALL_APPLICATION_PACKAGES: &str = "S-1-15-2-1";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
const CREATE_SUSPENDED: u32 = 0x4;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x400;
const STARTF_USESTDHANDLES: u32 = 0x100;
const HANDLE_FLAG_INHERIT: u32 = 1;
const ATTR_SECURITY_CAPABILITIES: usize = 0x0002_0009;
const ATTR_HANDLE_LIST: usize = 0x0002_0002;
const SE_GROUP_ENABLED: u32 = 4;
const WAIT_OBJECT_0: u32 = 0;
const JOB_LIMIT_ACTIVE_PROCESS: u32 = 0x8;
const JOB_LIMIT_PROCESS_MEMORY: u32 = 0x100;
const JOB_LIMIT_DIE_ON_UNHANDLED_EXCEPTION: u32 = 0x400;
const JOB_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
const JOB_EXTENDED_LIMIT_INFORMATION: i32 = 9;
const JOB_BASIC_UI_RESTRICTIONS: i32 = 4;
const JOB_UI_ALL: u32 = 0xFF;

#[repr(C)]
struct SidAndAttributes {
    sid: *mut c_void,
    attributes: u32,
}

#[repr(C)]
struct SecurityCapabilities {
    app_container_sid: *mut c_void,
    capabilities: *mut SidAndAttributes,
    capability_count: u32,
    reserved: u32,
}

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: Bool,
}

#[repr(C)]
struct StartupInfoW {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    geometry: [u32; 7],
    flags: u32,
    show_window: u16,
    reserved2_len: u16,
    reserved2: *mut u8,
    std_input: Handle,
    std_output: Handle,
    std_error: Handle,
}

#[repr(C)]
struct StartupInfoExW {
    info: StartupInfoW,
    attribute_list: *mut c_void,
}

#[repr(C)]
struct ProcessInformation {
    process: Handle,
    thread: Handle,
    process_id: u32,
    thread_id: u32,
}

#[repr(C)]
struct BasicLimit {
    per_process_user_time: i64,
    per_job_user_time: i64,
    flags: u32,
    min_working_set: usize,
    max_working_set: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
struct IoCounters([u64; 6]);

#[repr(C)]
struct ExtendedLimit {
    basic: BasicLimit,
    io: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory: usize,
    peak_job_memory: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreatePipe(
        read: *mut Handle,
        write: *mut Handle,
        attrs: *const SecurityAttributes,
        size: u32,
    ) -> Bool;
    fn SetHandleInformation(h: Handle, mask: u32, flags: u32) -> Bool;
    fn InitializeProcThreadAttributeList(
        list: *mut c_void,
        count: u32,
        flags: u32,
        size: *mut usize,
    ) -> Bool;
    fn UpdateProcThreadAttribute(
        list: *mut c_void,
        flags: u32,
        attr: usize,
        value: *mut c_void,
        size: usize,
        previous: *mut c_void,
        ret: *mut usize,
    ) -> Bool;
    fn DeleteProcThreadAttributeList(list: *mut c_void);
    fn CreateProcessW(
        app: *const u16,
        cmd: *mut u16,
        pa: *const c_void,
        ta: *const c_void,
        inherit: Bool,
        flags: u32,
        env: *const c_void,
        cwd: *const u16,
        si: *mut StartupInfoExW,
        pi: *mut ProcessInformation,
    ) -> Bool;
    fn CreateJobObjectW(attrs: *const c_void, name: *const u16) -> Handle;
    fn SetInformationJobObject(job: Handle, class: i32, info: *const c_void, len: u32) -> Bool;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> Bool;
    fn TerminateJobObject(job: Handle, code: u32) -> Bool;
    fn ResumeThread(thread: Handle) -> u32;
    fn WaitForSingleObject(h: Handle, millis: u32) -> u32;
    fn CloseHandle(h: Handle) -> Bool;
    fn GetLastError() -> u32;
    fn LocalFree(mem: *mut c_void) -> *mut c_void;
}

#[link(name = "advapi32")]
extern "system" {
    fn ConvertStringSidToSidW(text: *const u16, sid: *mut *mut c_void) -> Bool;
    fn ConvertSidToStringSidW(sid: *mut c_void, text: *mut *mut u16) -> Bool;
}

#[link(name = "userenv")]
extern "system" {
    fn CreateAppContainerProfile(
        name: *const u16,
        display: *const u16,
        description: *const u16,
        caps: *mut SidAndAttributes,
        count: u32,
        sid: *mut *mut c_void,
    ) -> i32;
    fn DeriveAppContainerSidFromAppContainerName(name: *const u16, sid: *mut *mut c_void) -> i32;
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn win_error(what: &str) -> LnError {
    // SAFETY: plain thread-local error read.
    LnError::Io(format!("{what} : erreur Windows {}", unsafe {
        GetLastError()
    }))
}

/// SID of the AppContainer (created on first use, then derived), kept for the whole process.
fn container_sid() -> Result<usize, LnError> {
    static SID: OnceLock<Result<usize, i32>> = OnceLock::new();
    SID.get_or_init(|| {
        let mut sid: *mut c_void = null_mut();
        let name = w(CONTAINER_NAME);
        let (display, description) = (w("Libris - plugins"), w("Plugins LNReader isolés"));
        // SAFETY: valid NUL-terminated UTF-16 strings and out pointer.
        let mut hr = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                display.as_ptr(),
                description.as_ptr(),
                null_mut(),
                0,
                &mut sid,
            )
        };
        if hr != 0 {
            // Already created (HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)): derive its SID.
            // SAFETY: as above.
            hr = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) };
        }
        if hr == 0 {
            Ok(sid as usize)
        } else {
            Err(hr)
        }
    })
    .map_err(|hr| LnError::Io(format!("AppContainer indisponible (0x{:08x})", hr as u32)))
}

pub fn available() -> bool {
    container_sid().is_ok()
}

fn sid_text(sid: *mut c_void) -> Option<String> {
    let mut text: *mut u16 = null_mut();
    // SAFETY: `sid` is a valid SID; the returned buffer is freed with LocalFree.
    unsafe {
        if ConvertSidToStringSidW(sid, &mut text) == 0 || text.is_null() {
            return None;
        }
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Some(out)
    }
}

fn icacls(dir: &Path, sid: &str, rights: &str) {
    let _ = Command::new("icacls")
        .arg(dir)
        .arg("/grant")
        .arg(format!("*{sid}:(OI)(CI)({rights})"))
        .args(["/T", "/C", "/Q"])
        .creation_flags_no_window()
        .output();
}

trait NoWindow {
    fn creation_flags_no_window(&mut self) -> &mut Self;
}
impl NoWindow for Command {
    fn creation_flags_no_window(&mut self) -> &mut Self {
        std::os::windows::process::CommandExt::creation_flags(self, CREATE_NO_WINDOW)
    }
}

/// Read-only access to the engine and Node folders for "ALL APPLICATION PACKAGES" (already true under Program
/// Files, needed for a per-user or portable install). Nothing is written, nothing else is opened up.
fn grant_read(dirs: &[&Path]) {
    for d in dirs {
        icacls(d, ALL_APPLICATION_PACKAGES, "RX");
    }
}

/// The work folder is the only place the container may write (cover images): modify rights for this container only.
fn grant_work(dir: &Path) -> Result<(), LnError> {
    static DONE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let mut done = DONE.lock().unwrap_or_else(|p| p.into_inner());
    if !done.iter().any(|d| d == dir) {
        let sid = sid_text(container_sid()? as *mut c_void)
            .ok_or_else(|| win_error("SID du conteneur"))?;
        icacls(dir, &sid, "M");
        done.push(dir.to_path_buf());
    }
    Ok(())
}

struct Owned(Handle);
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle owned by this guard.
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn pipe() -> Result<(Handle, Handle), LnError> {
    let attrs = SecurityAttributes {
        length: size_of::<SecurityAttributes>() as u32,
        descriptor: null_mut(),
        inherit: 1,
    };
    let (mut read, mut write): (Handle, Handle) = (null_mut(), null_mut());
    // SAFETY: valid out pointers; the attributes make both ends inheritable (the parent end is fixed afterwards).
    if unsafe { CreatePipe(&mut read, &mut write, &attrs, 0) } == 0 {
        return Err(win_error("CreatePipe"));
    }
    Ok((read, write))
}

/// One launch; `Err` only for failures to set the isolation up or start the process.
fn launch(job: &Job) -> Result<(String, String), LnError> {
    let sid = container_sid()? as *mut c_void;
    let canon = |p: &Path| p.canonical().unwrap_or_else(|_| p.to_path_buf());
    let (engine_dir, work_dir) = (canon(job.engine_dir), canon(job.work_dir));
    grant_work(&work_dir)?;

    let mut capability_sid: *mut c_void = null_mut();
    let internet = w(INTERNET_CLIENT);
    // SAFETY: valid string and out pointer.
    if unsafe { ConvertStringSidToSidW(internet.as_ptr(), &mut capability_sid) } == 0 {
        return Err(win_error("SID internetClient"));
    }
    let mut capabilities = [SidAndAttributes {
        sid: capability_sid,
        attributes: SE_GROUP_ENABLED,
    }];
    let mut security = SecurityCapabilities {
        app_container_sid: sid,
        capabilities: capabilities.as_mut_ptr(),
        capability_count: 1,
        reserved: 0,
    };

    let (in_read, in_write) = pipe()?;
    let (out_read, out_write) = pipe()?;
    let (err_read, err_write) = pipe()?;
    let guards = [Owned(in_read), Owned(out_write), Owned(err_write)]; // child ends: closed once the child owns them
    for parent_end in [in_write, out_read, err_read] {
        // SAFETY: valid handle; the parent side must not be inherited.
        unsafe { SetHandleInformation(parent_end, HANDLE_FLAG_INHERIT, 0) };
    }
    let mut inherited = [in_read, out_write, err_write];

    let mut size = 0usize;
    // SAFETY: the first call only reports the needed size.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size) };
    let mut buffer = vec![0u8; size];
    let list = buffer.as_mut_ptr().cast::<c_void>();
    // SAFETY: `buffer` has the size the API asked for and outlives the attribute list.
    unsafe {
        if InitializeProcThreadAttributeList(list, 2, 0, &mut size) == 0 {
            return Err(win_error("InitializeProcThreadAttributeList"));
        }
        let ok = UpdateProcThreadAttribute(
            list,
            0,
            ATTR_SECURITY_CAPABILITIES,
            (&raw mut security).cast(),
            size_of::<SecurityCapabilities>(),
            null_mut(),
            null_mut(),
        ) != 0
            && UpdateProcThreadAttribute(
                list,
                0,
                ATTR_HANDLE_LIST,
                inherited.as_mut_ptr().cast(),
                size_of_val(&inherited),
                null_mut(),
                null_mut(),
            ) != 0;
        if !ok {
            DeleteProcThreadAttributeList(list);
            return Err(win_error("Attributs du processus"));
        }
    }

    let mut info: StartupInfoExW = unsafe { std::mem::zeroed() };
    info.info.cb = size_of::<StartupInfoExW>() as u32;
    info.info.flags = STARTF_USESTDHANDLES;
    (
        info.info.std_input,
        info.info.std_output,
        info.info.std_error,
    ) = (in_read, out_write, err_write);
    info.attribute_list = list;

    // The container may not stat the drive root, which Node's realpath walk does: keep paths as given instead.
    let mut args: Vec<String> = vec![
        job.node.to_string_lossy().into_owned(),
        "--preserve-symlinks".into(),
        "--preserve-symlinks-main".into(),
        "engine.js".into(),
    ];
    args.extend(job.args.iter().map(|a| (*a).to_string()));
    let mut line = w(&command_line(&args));
    let env = env_block(&restricted_env(
        &|k| std::env::var_os(k),
        &work_dir,
        &engine_dir,
    ));
    let cwd: Vec<u16> = engine_dir
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut process: ProcessInformation = unsafe { std::mem::zeroed() };
    let flags = EXTENDED_STARTUPINFO_PRESENT
        | CREATE_SUSPENDED
        | CREATE_NO_WINDOW
        | CREATE_UNICODE_ENVIRONMENT;
    // SAFETY: every pointer is valid for the call; the child starts suspended so it can join the job first.
    let created = unsafe {
        CreateProcessW(
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            flags,
            env.as_ptr().cast(),
            cwd.as_ptr(),
            &mut info,
            &mut process,
        )
    };
    let created_error = if created == 0 {
        Some(win_error("Lancement isolé impossible"))
    } else {
        None
    };
    // SAFETY: list initialised above.
    unsafe { DeleteProcThreadAttributeList(list) };
    // SAFETY: capability SID allocated by ConvertStringSidToSidW.
    unsafe { LocalFree(capability_sid) };
    drop(guards);
    if let Some(error) = created_error {
        for h in [in_write, out_read, err_read] {
            // SAFETY: parent ends nobody else owns.
            unsafe { CloseHandle(h) };
        }
        return Err(error);
    }
    let (process_handle, thread_handle) = (Owned(process.process), Owned(process.thread));

    // SAFETY: plain job creation; limits mirror the old Python implementation.
    let job_handle = Owned(unsafe { CreateJobObjectW(null(), null()) });
    let mut limit: ExtendedLimit = unsafe { std::mem::zeroed() };
    limit.basic.flags = JOB_LIMIT_ACTIVE_PROCESS
        | JOB_LIMIT_PROCESS_MEMORY
        | JOB_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
        | JOB_LIMIT_KILL_ON_JOB_CLOSE;
    limit.basic.active_process_limit = 1;
    limit.process_memory_limit = MEMORY_LIMIT;
    let ui = JOB_UI_ALL;
    // SAFETY: structures live for the calls.
    let contained = unsafe {
        !job_handle.0.is_null()
            && SetInformationJobObject(
                job_handle.0,
                JOB_EXTENDED_LIMIT_INFORMATION,
                (&raw const limit).cast(),
                size_of::<ExtendedLimit>() as u32,
            ) != 0
            && SetInformationJobObject(
                job_handle.0,
                JOB_BASIC_UI_RESTRICTIONS,
                (&raw const ui).cast(),
                4,
            ) != 0
            && AssignProcessToJobObject(job_handle.0, process_handle.0) != 0
    };
    if !contained {
        let error = win_error("Objet Job");
        // SAFETY: the process never ran; closing the job (kill on close) or terminating it ends it.
        unsafe { TerminateJobObject(job_handle.0, 1) };
        for h in [in_write, out_read, err_read] {
            unsafe { CloseHandle(h) };
        }
        return Err(error);
    }
    // SAFETY: valid suspended thread.
    unsafe { ResumeThread(thread_handle.0) };
    drop(thread_handle);

    // SAFETY: each parent end is owned here and handed to exactly one File.
    let (stdin_file, stdout_file, stderr_file) = unsafe {
        (
            File::from_raw_handle(in_write as RawHandle),
            File::from_raw_handle(out_read as RawHandle),
            File::from_raw_handle(err_read as RawHandle),
        )
    };
    let input = job.stdin.to_string();
    std::thread::spawn(move || {
        use std::io::Write;
        let mut file = stdin_file;
        let _ = file.write_all(input.as_bytes());
    });
    let (out_t, err_t) = pump(Some(stdout_file), Some(stderr_file));
    let millis = job.timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
    // SAFETY: valid process handle.
    let finished = unsafe { WaitForSingleObject(process_handle.0, millis) } == WAIT_OBJECT_0;
    if !finished {
        // SAFETY: valid job handle; this ends the process and anything it started.
        unsafe { TerminateJobObject(job_handle.0, 1) };
    }
    drop(job_handle); // KILL_ON_JOB_CLOSE: nothing survives
    drop(process_handle);
    let (stdout, stderr) = (
        out_t.join().unwrap_or_default(),
        err_t.join().unwrap_or_default(),
    );
    if finished {
        Ok((stdout, stderr))
    } else {
        Err(super::sandbox::timed_out_error(job.timeout))
    }
}

pub fn run(job: &Job) -> Result<(String, String), LnError> {
    ensure_readable(job);
    launch(job)
}

/// Grants the container read access to the engine and Node folders once per engine folder, before the first launch.
/// The lock is held while `icacls` runs, so parallel source checks wait for it instead of failing.
fn ensure_readable(job: &Job) {
    static GRANTED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let mut granted = GRANTED.lock().unwrap_or_else(|p| p.into_inner());
    if !granted.iter().any(|d| d == job.engine_dir) {
        grant_read(&[job.engine_dir, job.node.parent().unwrap_or(job.node)]);
        granted.push(job.engine_dir.to_path_buf());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The container really denies what it promises: run in the Windows VM with Node installed (skipped without Node).
    #[test]
    fn container_confines_files_processes_and_loopback() {
        let Some(node) = super::super::sandbox::find_node() else {
            eprintln!("Node.js absent : test d’isolation ignoré");
            return;
        };
        let base = std::env::temp_dir().join(format!("libris-ln-appc-{}", std::process::id()));
        let (engine, work, private) =
            (base.join("engine"), base.join("work"), base.join("private"));
        for d in [&engine, &work, &private] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(private.join("secret.txt"), "secret").unwrap();
        std::fs::write(
            engine.join("engine.js"),
            r#"const fs = require('fs'), net = require('net'), cp = require('child_process');
const [priv, work, port] = process.argv.slice(2), r = {};
const ok = (f) => { try { f(); return true; } catch (e) { return false; } };
r.write_work = ok(() => fs.writeFileSync(work + '\\ok.txt', 'x'));
r.write_private = ok(() => fs.writeFileSync(priv + '\\nope.txt', 'x'));
r.read_private = ok(() => fs.readFileSync(priv + '\\secret.txt'));
const s = net.connect(+port, '127.0.0.1');
let done = false;
const fin = (v) => {
  if (done) return;
  done = true; r.loopback = v; s.destroy();
  fs.writeFileSync(work + '\\result.json', JSON.stringify(r));
  // Last: under the Job a second process must never run (CreateProcess fails or blocks until the timeout).
  try { cp.spawnSync(process.env.ComSpec, ['/c', 'echo x > "' + work + '\\pwned.txt"'], { timeout: 5000 }); } catch (e) {}
  process.exit(0);
};
s.on('connect', () => fin(true)); s.on('error', () => fin(false)); setTimeout(() => fin(false), 3000);
"#,
        )
        .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port().to_string();
        let (p, wk) = (private.to_string_lossy(), work.to_string_lossy());
        let args = [p.as_ref(), wk.as_ref(), port.as_str()];
        let job = Job {
            node: &node,
            engine_dir: &engine,
            work_dir: &work,
            args: &args,
            stdin: "",
            timeout: Duration::from_secs(20),
        };
        let outcome = run(&job); // may time out: a blocked CreateProcess is an acceptable refusal
        let r: serde_json::Value = std::fs::read_to_string(work.join("result.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| panic!("no result from the engine: {outcome:?}"));
        eprintln!("isolation : {r} ; fin : {outcome:?}");
        assert_eq!(
            r["write_work"], true,
            "the work folder must be writable: {r}"
        );
        assert_eq!(
            r["write_private"], false,
            "writing outside must be denied: {r}"
        );
        assert_eq!(
            r["read_private"], false,
            "reading personal files must be denied: {r}"
        );
        assert_eq!(
            r["loopback"], false,
            "loopback (Libris itself) must be unreachable: {r}"
        );
        assert!(
            !work.join("pwned.txt").exists(),
            "the Job must refuse a second process"
        );
        drop(listener);
        let _ = std::fs::remove_dir_all(&base);
    }
}
