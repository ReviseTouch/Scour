fn main() {
    // On a thread of its own with a large stack, as the desktop window's is:
    // Slint's compiler recurses over the interface.
    std::thread::Builder::new()
        .name("slint-build".into())
        .stack_size(64 * 1024 * 1024)
        .spawn(|| slint_build::compile("ui/phone.slint").expect("the interface does not compile"))
        .expect("a thread for the interface compiler")
        .join()
        .expect("the interface compiler panicked");
}
