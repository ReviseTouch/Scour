//! The service's program. Everything is in the library, which the phone's
//! app also runs, on threads of its own.

fn main() -> anyhow::Result<()> {
    scourd::main()
}
