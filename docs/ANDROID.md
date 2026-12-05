# Android: the window on a phone, and a launcher beside the home screen

Design and feasibility, 5 December 2026. Nothing here is built. The owner
said two things: only the Slint window goes to Android (the page and the
terminal do not), and on a phone Scour should be a helper launcher as well as
a file search. The picture is the mock,
https://claude.ai/artifact/Qbqsq9kxYtBgGZkrBPnZMM — eleven phone screens with
the options side by side and the open decisions beside each row. This file is
what it would take. §8 lists the decisions that are the owner's.

---

## 1. The shape on a phone

One APK, one process, two halves joined by the socket they already speak:

```
  ┌──────────────── one Android process ────────────────┐
  │  main thread: Slint (Android backend, Skia)         │
  │     the mobile face — scour-client, scour-ui, …     │
  │                     │ local socket in filesDir       │
  │  worker threads: the service — engine, index,       │
  │     scour-source-fs over /storage/emulated/0 + SD   │
  └─────────────────────────────────────────────────────┘
```

- **The service runs inside the app, not as a service of Android's.** A
  child process (`scourd` packed as `lib*.so` and exec'd from
  `nativeLibraryDir`) is possible, but Android 12 and later kill "phantom"
  child processes past 32 across all apps and those that burn CPU in the
  background; a second Android process (`android:process`) needs a Java
  `Service` class. A thread pays neither.
- **The face still does not link the engine.** A new host crate,
  `apps/scour-android` (`cdylib`, `android_main`), is the wiring for both
  halves, as `scourd/src/wire.rs` is today: it starts the service on its
  threads, then the face, and the face talks to it over `scour-client` like
  every other face. `apps/scourd/tests/layers.rs` gains one row for it. For
  that, `scourd` becomes a library with a thin `main.rs`.
- **The index lives while the app does.** Android stops a process it does
  not see; the index is on disk (memory-mapped), so the next start opens it
  and reconciles (§3). Nothing runs in the background unless §8.12 says so.
- **Where things are.** `directories` finds no home on Android (`dirs-sys`
  returns `None` there), so `scour-config` would put the index in `.` — the
  root, unwritable. The host sets `HOME` to `AndroidApp::internal_data_path()`
  before anything reads it, or `scour-config` gains an Android arm. The socket
  goes in the same folder (well under 108 bytes).

---

## 2. Slint on Android

| | |
|---|---|
| backend | `backend-android-activity-06` (android-activity 0.6), Slint's own; the window's pin, `=1.19.1`, has it |
| entry | the crate is a `cdylib`; `#[unsafe(no_mangle)] fn android_main(app: slint::android::AndroidApp)` calls `slint::android::init(app)` |
| activity | `android.app.NativeActivity` or a subclass; no Gradle needed for that |
| lowest Android | API 26 (8.0), Slint's floor |
| renderer | **Skia only**. The Android backend depends on `i-slint-renderer-skia` and creates `SkiaRenderer` itself; the software renderer the desktop chose is not offered there |
| build | `cargo-apk`, `cargo-apk2`, xbuild (from git; the crates.io 0.2.0 is stale), or `cargo-ndk` inside a Gradle project. The Skia build wants clang on the host; Slint's guide for its next release asks for NDK r30 or newer with its prebuilt Skia (older ones build, then crash at start), else `FORCE_SKIA_BUILD=1`. This machine has the SDK, NDK r28.2, `cargo-ndk`, `adb`, an emulator and the `aarch64-linux-android` target |
| Java | the backend compiles one Java file of its own at build time (`javac` + `d8` from the SDK) and loads it: the keyboard, the selection handles and their menu, insets, dark mode, font scale, Back |

What the window can use, all in 1.19.1 (`builtin_elements.rs`):

- `Window.safe-area-insets`, `virtual-keyboard-position`,
  `virtual-keyboard-size` — the query bar sits above the keyboard (mock 1B)
  and nothing is put under the gesture bar.
- `TextInput.input-method-hints`, and **`preedit-text`**, out, marked
  internal and undocumented. It matters: the window draws its own query lines
  over an invisible `TextInput` (`scour_ui::wrap`), and a Turkish keyboard
  holds the word being typed as a composition, outside `text`, until a space.
  Unless the drawn line shows `preedit-text` at the caret, "rapor" stays
  invisible until it is finished. First thing to try on a phone (§7, step 0).

**Two desktop decisions do not survive the move.** CPU drawing (Cargo.toml's
long comment, measured twice) — on Android Skia is the only renderer, so the
measurement there is Skia against nothing; and "no animation" holds only for
what Scour draws: the system's own keyboard and sheets move. Nothing of
Scour's animates — no ripple on a press, no sliding sheet; a pressed row takes
its colour in one step, as on the desktop.

Width: the desktop window is a sidebar, a table of twelve columns and a
380 px preview. A phone is 360–412 dp wide. The mobile face is its own
`.slint` (`ui/mobile.slint`), importing `theme.slint` and `types.slint` and the
icons, not a squeezed `main.slint`: a row is two lines (name and size; folder
and date), 60 dp; the sidebar's kinds become a rail of chips under the query;
the right-click menu becomes a sheet.

---

## 3. Where the index comes from

### What Android lets an app read

| Android | without asking | with permission |
|---|---|---|
| 8–9 (API 26–28) | its own folders | `READ_EXTERNAL_STORAGE`: all of shared storage |
| 10 (29) | its own folders | as 9, only with `requestLegacyExternalStorage` |
| 11+ (30) | its own folders; media it made | **`MANAGE_EXTERNAL_STORAGE`** ("All files access", a switch the person turns on in a system page): everything under `/storage/emulated/0` and SD cards by path, **except `Android/data` and `Android/obb`** |
| 13+ (33) | — | `READ_MEDIA_IMAGES/VIDEO/AUDIO`: pictures, video, sound only; no documents |
| 14+ (34) | — | the person may grant only *some* photos |

For a file search only All files access is the product: without it there are
no PDFs, no Download, no WhatsApp documents. Google Play allows it for apps
whose core purpose is on-device file search, after a declaration form and a
review. Outside Play (GitHub, F-Droid) it is the person's switch alone.

`Android/data` and `/obb` are not readable by any app since Android 11, with
any permission. The settings say so (mock 4A); a folder Scour cannot see is
named, never weighed as zero — the rule `coverage` already keeps.

### How it is read

- **The walk is the walk.** With All files access `std::fs` reads
  `/storage/emulated/0` (through Android's FUSE layer) and
  `/storage/XXXX-XXXX` for each SD card or stick. `scour-source-fs` does that
  today; a phone holds tens or hundreds of thousands of files, not five
  million. The volumes come from `StorageManager.getStorageVolumes()` over JNI
  (`scour-volumes` has no Android arm; `/proc/self/mounts` shows FUSE and
  bind mounts, not what a person calls a card).
- **Changes, while the app is open**: inotify through `notify` (it builds for
  Android). Whether inotify sees writes made by other apps through FUSE —
  Android 12 passes reads and writes straight to the lower file system — and
  how many watches the kernel allows (`/proc/sys/fs/inotify/max_user_watches`)
  must be measured on a phone. fanotify needs privileges no app has.
- **Changes, since last time**: `MediaStore.getGeneration()` and the
  `GENERATION_MODIFIED` column (Android 11+) name every row MediaProvider
  touched since a number — a change journal, like the USN journal on Windows,
  and treated the same way: a hint, followed by the reconciliation pass every
  source already gets. Which non-media files MediaProvider records (folders
  holding `.nomedia`, files written by root, SD cards) is to be measured.
- **Not SAF.** The Storage Access Framework asks a content provider over
  binder for every folder, cannot be granted the root of internal storage or
  `Download` since Android 11, and is for "this one folder", not for an index.

### The service as an Android service

Possible, not chosen. A foreground service needs a lasting notification and a
declared type; Android 15 limits `dataSync` to six hours a day. A periodic
job (JobScheduler or WorkManager) "while charging" is the quiet option, and
needs a Java class, hence Gradle (§6). Neither is needed for a first version:
an index reconciled when the app comes forward is what a phone's file search
is.

---

## 4. Applications: listing and starting

`scour-apps` keeps its signature; Android is one more `os` module,
`crates/scour-apps/src/android.rs`. Matching and order stay in
`scour_ui::apps`, so the phone answers as the desktop does.

| `scour-apps` | Android |
|---|---|
| `installed()` | `PackageManager.queryIntentActivities(Intent(MAIN).addCategory(LAUNCHER), 0)`, or `LauncherApps.getActivityList(null, user)` for each profile (work profile apps badged) |
| `App.id` | `package/activity`, the component name: stable, and what `Runs` counts by |
| `App.name` | `ResolveInfo.loadLabel(pm)`, in the phone's language |
| `App.generic` | `ApplicationInfo.getCategoryTitle(ctx, category)` (API 26): "Productivity", "Audio"… Many apps declare none (§8.6) |
| `App.also` | the package name; the label in English where cheap |
| `App.icon` | `loadIcon` / `getBadgedIcon` → `Drawable` drawn into a `Bitmap` → RGBA bytes → `slint::SharedPixelBuffer`. Not a path: `App.icon` gains a pixels arm, or the face asks by id |
| `App.from` | `Installed`; a work-profile app says so; `Flatpak`/`Snap`/`Store` never occur |
| `start` | `Intent` with the component, `FLAG_ACTIVITY_NEW_TASK`, `context.startActivity` — or `LauncherApps.startMainActivity` for another profile |
| `actions` | app shortcuts (`LauncherApps.getShortcuts`) are given only to the default home app; for a helper launcher, none |
| `Freshness` | no folder to watch: `PackageManager.getChangedPackages(sequence)` (API 26) says whether anything was installed or removed since the last reading |
| `portable()` | `None`: an `.apk` in the index is a file, opened by the system's installer like any file |
| `Runs` | `runs.tsv` beside the index, as now (once §1's `HOME` is set) |

**Visibility.** From Android 11 another app's activities are filtered unless
the manifest asks. A `<queries>` entry for `MAIN` + `LAUNCHER` makes every
launchable activity visible without `QUERY_ALL_PACKAGES` (which Play reviews).
This is the pattern launchers use; it is to be checked on a current Android
before relying on it.

**JNI.** `android-activity` registers the VM and the activity with
`ndk-context`; the `jni` crate (0.22, Slint's) reaches them from
`scour-apps` without the crate knowing about Slint. Calls are made off the
drawing thread, as `installed()` already must be.

---

## 5. Files: open, share, trash

| action (`scour_ui::menu`) | Android |
|---|---|
| Open | `Intent.ACTION_VIEW` with a `content://` address. A `file://` one throws since Android 7. MediaStore's own (`content://media/external/file/<id>`, looked up by path) needs no provider of ours; a `FileProvider` needs a Java class in the manifest (§6) |
| Open with… | the same `Intent` through `Intent.createChooser` |
| Send to… / the strip's "File" | `ACTION_SEND` — the system's share sheet (§8.8) |
| Copy the path / name | `ClipboardManager` over JNI; `scour-clip` (a subprocess) does not apply |
| Move to trash | `MediaStore.createTrashRequest` (Android 11+): the system asks, keeps it 30 days. `scour-trash`'s freedesktop trash does not apply |
| Delete permanently…, Rename… | `std::fs` with All files access, then `MediaScannerConnection.scanFile` so the gallery agrees |
| Open its folder | no standard intent opens a folder in the system's file manager; a `DocumentsContract` address works on many phones, not all (§8.9) |
| Drag as a file, Export CSV | not on a phone: the menu table's `except` gains the face |
| Play, preview a PDF | the system's player via `ACTION_VIEW`; `android.graphics.pdf.PdfRenderer` draws PDF pages to bitmaps (API 21) where the desktop runs Poppler |

---

## 6. Without Gradle, and when Gradle becomes necessary

A NativeActivity APK built by `cargo-apk` or xbuild needs no Java of ours, and
covers the first version: the window, the index, the applications (JNI),
opening through MediaStore addresses, sharing, the trash request.

Anything Android starts by class name needs a Java (or Kotlin) class in the
APK's `classes.dex` and its manifest: a Quick Settings tile
(`TileService`), a `FileProvider`, a job that runs while charging, a widget,
being the home app with its own shortcuts. That means a small Gradle project
around the Rust library, built with `cargo-ndk` (installed on this machine).
It is the step to take when §8.11 or §8.12 asks for one of them, not before.

Since November 2025 Play asks new apps and updates targeting Android 15 or
later for native libraries aligned to 16 KB pages; NDK r28 links that way by
default.

---

## 7. What moves, what does not

Measured on this machine, 5 December 2026, with nothing changed:
`derle cargo ndk -t arm64-v8a -P 30 check --keep-going -p …`, the target
directory under `/var/tmp` (removed after). **Every crate the service and a
face need type-checks for `aarch64-linux-android`, `scourd` included — no
error, no warning, 19 s.** The work is not in compiling; it is in the arms
that compile and then do the wrong thing, because Rust's `target_os` is
`"android"` there, not `"linux"`, while `cfg(unix)` stays true. Linking
against Android's libc was not tried.

| crate | checks | on a phone |
|---|---|---|
| `scour-core`, `scour-query`, `scour-proto`, `scour-ipc`, `scour-client`, `scour-page`, `scour-settings`, `scour-i18n`, `scour-ui`, `scour-flow`, `scour-formats`, `scour-export`, `scour-dupes` | yes | as they are |
| `scour-index-native`, `scour-engine`, `scour-textcache`, `scour-extract`, `scour-doctext`, `scour-tags` | yes | as they are |
| `scour-grep` | yes | its Linux arms (letting the page cache go, `FIEMAP` order) fall to the plain path; `surefoot` takes its fallback arm, the architecture's "unnamed disk" |
| `scour-source-fs` | yes | walks as it does; the watcher is its non-Linux one (`notify`, inotify on Android); fanotify is Linux-only by `cfg` |
| `scourd` | yes | as a library inside the host (§1) |
| `scour-config` | yes | wrong at run time: no home, so the index would go in `.` (§1) |
| `scour-volumes`, `scour-places` | yes | answer nothing, or the desktop's folder names: Android needs `StorageManager` and `Environment.DIRECTORY_*` |
| `scour-apps` | yes | wrong at run time: Android matches its `unix, not macos` arm and reads desktop entries that are not there — an empty list. Needs `android.rs` (§4) |
| `scour-trash`, `scour-openers`, `scour-thumbs` | yes | freedesktop's trash, desktop entries, the XDG thumbnail cache: none exists there; MediaStore instead (§5) |
| `scour-preview` | yes | as it is; PDF pages through `PdfRenderer` |
| `scour-update` | yes | runs `curl`, which Android does not have: off, or the store updates |
| `scour-launch` | yes | unused: the service is a thread |
| `scour-gui` | **no** | `rfd` (file dialogs) has no Android arm, and winit's `android-activity` wants a feature chosen. The mobile face is a new crate on Slint's Android backend, not this one |

Not tried: `scour-media` (GStreamer by `dlopen`: would find nothing; the
system's player plays instead), `scour-clip`, `scour-hotkey`, `scour-sendto`
(none apply), and `scour-drag`, which already leaves Android out.

---

## 8. Decisions for the owner

The mock shows each with its options side by side.

1. Where the query sits: on top, as on the desktop (1A), or at the bottom
   above the keyboard (1B).
2. Paths shown as `Dahili/…` and `SD/…`, or in full (`/storage/emulated/0/…`).
3. A tap on a file: open it in the system's app, or Scour's own preview, full
   screen.
4. Applications above the files on plain words: rows as on the desktop (2A,
   three) or a strip of icons as a launcher (2B, four).
5. `app:` alone: a list (2C) or a grid (2D).
6. The line beside an application: Android's category, and for the many
   without one "Application" as the desktop rule says, or nothing.
7. A long press: the action sheet (3A) or selection (3B, the menu under ⋮).
8. The strip's first short action: the desktop's "File" (copy the file) is
   rarely pasteable on a phone — "Share" instead?
9. "Open its folder": list that folder in Scour, or hand it to the system's
   Files app (not every phone).
10. First start: which button leads — all files, media only, applications
    only.
11. How Scour is reached: a Quick Settings tile, a home-screen shortcut, or
    being the home app outright; helper or launcher.
12. Kept current: while open only, also in the background while charging,
    or always (with a lasting notification).
13. Where it is published: Google Play (declaration and review for All files
    access) or GitHub and F-Droid only.
14. The oldest Android: 11 (API 30 — All files access and the MediaStore
    generation both start there) or 8 (Slint's floor, with a second storage
    path for 8–10).

---

## 9. The road, in steps that each end in something on a phone

0. **A window on a phone.** An empty `android_main` with the mobile
   `.slint`'s query bar: does the APK build here, start, show Turkish typing
   as it is typed (`preedit-text`), move above the keyboard, keep out of the
   gesture bar. Size of the APK and time to first frame, written down.
1. **The crates on Android.** They already compile (§7); make the last
   column right: `target_os = "linux"` arms that only mean "has `/proc`"
   become `any(linux, android)`, the rest stay Linux; `scour-apps`'s Linux arm
   stops matching Android; `scour-config`'s home. `cargo ndk check` joins
   `scripts/check`, so it stays so.
2. **The service in the app.** `scourd` as a library; `apps/scour-android`
   wires it on threads, socket in the app's folder, the layers test knows it.
   Walk shared storage and the SD cards; measure files, seconds and memory on
   a real phone.
3. **The mobile face.** Query bar, rail, list, the apps block, the long-press
   sheet, settings, first start — as the mock, once §8 is answered.
4. **Applications.** `scour-apps/src/android.rs`; icons; start; `Runs`.
5. **File actions.** Open, share, copy, trash, rename, delete (§5).
6. **Staying current.** inotify and the MediaStore generation, measured;
   then §8.12.
7. **Gradle, if asked.** Tile, `FileProvider`, background job (§6).
8. **Publishing.** Signing, 16 KB pages, the store or stores of §8.13.

The order puts the risks first: the keyboard (step 0) and whether the crates
build (step 1) decide the rest; the face is drawn once the questions in §8
have answers.
