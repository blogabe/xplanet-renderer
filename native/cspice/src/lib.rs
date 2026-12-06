//! A narrow, safe wrapper around an already-installed CSPICE library.
//! It serializes the library’s global kernel pool and keeps its FFI outside the renderer.

use std::{
    ffi::{CStr, CString, c_char, c_double, c_int},
    io,
    path::Path,
    sync::{Mutex, MutexGuard},
};

static KERNEL_POOL: Mutex<()> = Mutex::new(());

unsafe extern "C" {
    fn erract_c(op: *const c_char, len: c_int, action: *mut c_char);
    fn errprt_c(op: *const c_char, len: c_int, list: *mut c_char);
    fn furnsh_c(path: *const c_char);
    fn kclear_c();
    fn reset_c();
    fn failed_c() -> c_int;
    fn getmsg_c(option: *const c_char, length: c_int, message: *mut c_char);
    fn spkgps_c(
        target: c_int,
        et: c_double,
        frame: *const c_char,
        observer: c_int,
        position: *mut c_double,
        light_time: *mut c_double,
    );
    fn bodc2n_c(code: c_int, len: c_int, name: *mut c_char, found: *mut c_int);
    fn tkvrsn_c(item: *const c_char) -> *const c_char;
}

/// An exclusive kernel pool for one render or diagnostic request.
pub struct KernelPool {
    _lock: MutexGuard<'static, ()>,
}
impl KernelPool {
    /// Start a new pool in returning-error mode, with no previous kernels.
    pub fn new() -> io::Result<Self> {
        let guard = KERNEL_POOL
            .try_lock()
            .map_err(|_| io::Error::other("a CSPICE kernel pool is already active"))?;
        let mut action = *b"RETURN\0";
        let mut print = *b"NONE\0";
        // SAFETY: the lock is exclusively held. All C strings are NUL terminated
        // and each mutable buffer is sized to the length passed to CSPICE.
        unsafe {
            reset_c();
            erract_c(
                c"SET".as_ptr(),
                action.len() as c_int,
                action.as_mut_ptr().cast(),
            );
            errprt_c(
                c"SET".as_ptr(),
                print.len() as c_int,
                print.as_mut_ptr().cast(),
            );
            kclear_c();
        }
        let pool = Self { _lock: guard };
        pool.result()?;
        Ok(pool)
    }

    /// Read one local SPICE kernel into the exclusive pool.
    pub fn load(&self, path: &Path) -> io::Result<()> {
        let text = path.to_str().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "CSPICE path is not UTF-8")
        })?;
        let cpath = CString::new(text)?;
        // SAFETY: the live CString is NUL terminated and self holds the global lock.
        unsafe {
            furnsh_c(cpath.as_ptr());
        }
        self.result()
    }

    /// Return the geometric J2000 position in km at seconds past J2000.
    pub fn position(&self, target: i32, et: f64, observer: i32) -> io::Result<[f64; 3]> {
        if !et.is_finite() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "non-finite ephemeris time",
            ));
        }
        let mut position = [0.; 3];
        let mut light_time = 0.;
        // SAFETY: CSPICE expects a writable three-double vector, one light-time
        // double and a constant NUL-terminated frame string. The lock is held.
        unsafe {
            spkgps_c(
                target,
                et,
                c"J2000".as_ptr(),
                observer,
                position.as_mut_ptr(),
                &mut light_time,
            );
        }
        self.result()?;
        if !position.into_iter().all(f64::is_finite) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "CSPICE returned a non-finite position",
            ));
        }
        Ok(position)
    }

    /// Look up a NAIF code in the loaded pool’s body-name table.
    pub fn name(&self, id: i32) -> Option<String> {
        let mut data = [0u8; 128];
        let mut found = 0;
        // SAFETY: the pool lock remains held and the two output buffers are
        // valid, writable and sized as declared in CSPICE's C interface.
        unsafe {
            bodc2n_c(
                id,
                data.len() as c_int,
                data.as_mut_ptr().cast(),
                &mut found,
            );
        }
        self.result().ok()?;
        if found == 0 {
            return None;
        }
        Some(
            CStr::from_bytes_until_nul(&data)
                .ok()?
                .to_str()
                .ok()?
                .to_owned(),
        )
    }

    /// Runtime toolkit version, e.g. CSPICE_N0067.
    pub fn version(&self) -> &str {
        // SAFETY: tkvrsn_c returns a NUL-terminated static toolkit string.
        unsafe { CStr::from_ptr(tkvrsn_c(c"TOOLKIT".as_ptr())) }
            .to_str()
            .unwrap_or("unknown CSPICE")
    }

    fn result(&self) -> io::Result<()> {
        let mut message = [0u8; 1841];
        // SAFETY: self holds the lock and the mutable message range is exactly
        // the supplied size. Reset the CSPICE error flag before the next API call.
        unsafe {
            if failed_c() == 0 {
                return Ok(());
            }
            getmsg_c(
                c"SHORT".as_ptr(),
                message.len() as c_int,
                message.as_mut_ptr().cast(),
            );
            reset_c();
        }
        let short = CStr::from_bytes_until_nul(&message)
            .map_or("SPICE error".into(), |s| s.to_string_lossy());
        Err(io::Error::other(short.into_owned()))
    }
}

impl Drop for KernelPool {
    fn drop(&mut self) {
        // SAFETY: the guard is live until the end of Drop and no buffers are passed.
        unsafe {
            reset_c();
            kclear_c();
        }
    }
}
