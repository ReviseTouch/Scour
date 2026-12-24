//! `scour-phone`: the phone's window on the desktop, the size of a phone. The
//! phone itself enters through `android_main`.

fn main() {
    #[cfg(not(target_os = "android"))]
    if let Err(e) = scour_android::run() {
        eprintln!("scour-phone: {e}");
        std::process::exit(1);
    }
}
