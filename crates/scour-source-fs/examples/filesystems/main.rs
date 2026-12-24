//! The measuring is `unix.rs`: it asks for inode numbers and mode bits, which
//! Windows has not.

#[cfg(unix)]
mod unix;

fn main() {
    #[cfg(unix)]
    unix::main();
    #[cfg(not(unix))]
    eprintln!("filesystems: measured on Unix only");
}
