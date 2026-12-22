#!/bin/sh
# Makes the programs `tests/programs.rs` reads, with clang and Rust's own
# linker, on a Mac: ./make.sh. They are kept, so a test needs neither.
set -e
cd "$(dirname "$0")"
lib=$(dirname "$(find ~/.rustup/toolchains -name libLLVM.dylib | head -1)")
lld=$(find "$(dirname "$lib")" -name rust-lld | head -1)
link() { DYLD_LIBRARY_PATH="$lib" "$lld" "$@"; }
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
cat > "$tmp/library.c" <<'C'
int add(int x) { return x + 1; }
int answer = 42;
C
cat > "$tmp/program.c" <<'C'
extern int add(int);
int greet(void) { return 7; }
void _start(void) { add(2); for (;;); }
C
cat > "$tmp/driver.c" <<'C'
#define SAYS(n, s) __attribute__((section(".modinfo"), used)) static const char n[] = s;
SAYS(a, "license=GPL") SAYS(b, "description=A sample driver") SAYS(c, "author=Somebody")
SAYS(d, "version=1.4") SAYS(e, "depends=usbcore,mii") SAYS(f, "vermagic=6.17.1 SMP preempt")
SAYS(g, "name=sample")
int init_module(void) { return 0; }
C
elf() { clang -target "$1-linux-gnu" -fPIC -ffreestanding -Oz -fno-ident -c "$tmp/$2.c" -o "$3"; }
elf aarch64 library "$tmp/l.o"
elf x86_64 library "$tmp/m.o"
elf x86_64 program "$tmp/p.o"
elf x86_64 driver driver.ko
link -flavor gnu -s -shared -soname libsample.so.2 "$tmp/l.o" -o library.so
link -flavor gnu -shared -soname libsample.so.2 "$tmp/m.o" -o "$tmp/m.so"
link -flavor gnu -s -E -pie --dynamic-linker /lib64/ld-linux-x86-64.so.2 -rpath '$ORIGIN/../lib' \
  "$tmp/p.o" "$tmp/m.so" -o program.elf
clang -target x86_64-windows-msvc -Oz -c "$tmp/library.c" -o "$tmp/l.obj"
link -flavor link /dll /noentry /timestamp:1700000000 /noimplib /export:add /export:answer,DATA \
  /out:library.dll "$tmp/l.obj"
clang -target x86_64-apple-macos10.15 -Oz -dynamiclib -install_name /usr/lib/libsample.2.dylib \
  -current_version 2.1.0 "$tmp/library.c" -o library.dylib
strip -x library.dylib
