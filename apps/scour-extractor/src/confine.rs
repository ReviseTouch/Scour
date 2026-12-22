//! What a document that takes a library over can reach: the pipe it came by.
//!
//! The reader needs memory and its two pipes, so the rest is given up before the
//! first document: no file opened, no connection, no other program. As far as the
//! system offers it; where it refuses, the reader works as it did.

/// Give up everything but what is open already. Says whether the system agreed.
#[cfg(target_os = "macos")]
pub fn confine() -> bool {
    use std::ffi::{c_char, c_int};
    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
    }
    // How many cores there are is asked by the allocator and by thread pools.
    let profile = c"(version 1)(deny default)(allow sysctl-read)";
    let mut error = std::ptr::null_mut();
    // SAFETY: a profile ending in a nul; the message, if any, is left to the exit.
    unsafe { sandbox_init(profile.as_ptr(), 0, &mut error) == 0 }
}

/// Give up everything but what is open already. Says whether the system agreed.
///
/// A list of what is refused, not of what is allowed: the C library's own needs
/// differ by version, and a call missing from an allowed list kills the reader.
#[cfg(target_os = "linux")]
pub fn confine() -> bool {
    // Load a word of what is asked, compare it with a constant, answer.
    const LOAD: u16 = 0x20;
    const IS: u16 = 0x15;
    const AT_LEAST: u16 = 0x35;
    const ANSWER: u16 = 0x06;

    #[cfg(target_arch = "x86_64")]
    const ARCH: u32 = 0xc000_003e;
    #[cfg(target_arch = "aarch64")]
    const ARCH: u32 = 0xc000_00b7;
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    return false;

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        let refused = refused();
        let step = |code: u16, k: u32, yes: u8, no: u8| libc::sock_filter {
            code,
            jt: yes,
            jf: no,
            k,
        };
        let refuse = libc::SECCOMP_RET_ERRNO | libc::EPERM as u32;
        // `seccomp_data`: the call's number, then the architecture it is one of.
        let mut program = vec![
            step(LOAD, 4, 0, 0),
            step(IS, ARCH, 1, 0),
            step(ANSWER, refuse, 0, 0),
            step(LOAD, 0, 0, 0),
            // The other numbering an x86 kernel answers to.
            step(AT_LEAST, 0x4000_0000, 0, 1),
            step(ANSWER, refuse, 0, 0),
        ];
        for call in refused {
            program.push(step(IS, call as u32, 0, 1));
            program.push(step(ANSWER, refuse, 0, 0));
        }
        program.push(step(ANSWER, libc::SECCOMP_RET_ALLOW, 0, 0));
        let filter = libc::sock_fprog {
            len: program.len() as u16,
            filter: program.as_mut_ptr(),
        };
        // SAFETY: a filter that outlives the calls; both concern this process alone.
        unsafe {
            libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
                && libc::prctl(
                    libc::PR_SET_SECCOMP,
                    libc::SECCOMP_MODE_FILTER,
                    &raw const filter,
                ) == 0
        }
    }
}

/// The calls that reach a file by name, another machine or another process.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn refused() -> Vec<libc::c_long> {
    let mut calls = vec![
        libc::SYS_openat,
        libc::SYS_openat2,
        libc::SYS_open_by_handle_at,
        libc::SYS_unlinkat,
        libc::SYS_renameat2,
        libc::SYS_linkat,
        libc::SYS_symlinkat,
        libc::SYS_mkdirat,
        libc::SYS_mknodat,
        libc::SYS_fchmodat,
        libc::SYS_fchownat,
        libc::SYS_truncate,
        libc::SYS_mount,
        libc::SYS_chroot,
        libc::SYS_socket,
        libc::SYS_socketpair,
        libc::SYS_connect,
        libc::SYS_execve,
        libc::SYS_execveat,
        libc::SYS_ptrace,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_pidfd_open,
        libc::SYS_kill,
        libc::SYS_bpf,
        libc::SYS_userfaultfd,
        // Opens and connects without a call of either name.
        libc::SYS_io_uring_setup,
    ];
    #[cfg(target_arch = "x86_64")]
    calls.extend([
        libc::SYS_open,
        libc::SYS_creat,
        libc::SYS_unlink,
        libc::SYS_rename,
        libc::SYS_renameat,
        libc::SYS_link,
        libc::SYS_symlink,
        libc::SYS_mkdir,
        libc::SYS_rmdir,
        libc::SYS_mknod,
        libc::SYS_chmod,
        libc::SYS_chown,
        libc::SYS_fork,
        libc::SYS_vfork,
    ]);
    calls
}

/// Windows has the service's job object, which starts no second process.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn confine() -> bool {
    false
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;

    /// The smallest PDF that says `word`.
    fn one_page(word: &str) -> Vec<u8> {
        let show = format!("BT /F 12 Tf 20 100 Td ({word}) Tj ET");
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R\
             /Resources<</Font<</F 5 0 R>>>>>>"
                .to_owned(),
            format!("<</Length {}>>stream\n{show}\nendstream", show.len()),
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_owned(),
        ];
        let (mut out, mut at) = (String::from("%PDF-1.4\n"), Vec::new());
        for (n, body) in objects.iter().enumerate() {
            at.push(out.len());
            out += &format!("{} 0 obj\n{body}\nendobj\n", n + 1);
        }
        let table = out.len();
        out += "xref\n0 6\n0000000000 65535 f \n";
        for offset in at {
            out += &format!("{offset:010} 00000 n \n");
        }
        out += &format!("trailer\n<</Size 6/Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n");
        out.into_bytes()
    }

    /// In a process of its own, since there is no way back: files, connections
    /// and programs are refused, and a document is read as before.
    #[test]
    fn a_confined_reader_reaches_nothing_and_still_reads() {
        const INSIDE: &str = "SCOUR_CONFINED_TEST";
        if std::env::var_os(INSIDE).is_none() {
            let out = std::process::Command::new(std::env::current_exe().expect("this test"))
                .args([
                    "--exact",
                    "confine::tests::a_confined_reader_reaches_nothing_and_still_reads",
                ])
                .args(["--nocapture", "--test-threads=1"])
                .env(INSIDE, "1")
                .output()
                .expect("run");
            let said = String::from_utf8_lossy(&out.stdout);
            let why = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{said}{why}");
            return;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
        let address = listener.local_addr().expect("address");
        let own = std::env::current_exe().expect("this test");
        let spot = std::env::temp_dir().join(format!("scour-confined-{}", std::process::id()));
        assert!(std::fs::File::open(&own).is_ok());

        assert!(confine(), "the system refused");
        assert!(std::fs::File::open(&own).is_err(), "read a file");
        assert!(std::fs::write(&spot, b"x").is_err(), "wrote a file");
        assert!(std::net::TcpStream::connect(address).is_err(), "connected");
        assert!(
            std::process::Command::new("/bin/ls").output().is_err(),
            "ran a program"
        );

        let answer = crate::answer("pdf", 1 << 20, &one_page("Merhaba"));
        assert!(
            matches!(&answer, scour_extract::wire::Answer::Words(w) if w.contains("Merhaba")),
            "{answer:?}"
        );
        assert!(
            std::thread::spawn(|| 1).join().is_ok(),
            "a thread still starts"
        );
    }
}
