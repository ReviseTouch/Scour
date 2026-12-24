# Android: the window on a phone, and a launcher beside the home screen

Design and feasibility, 5 December 2026. Nothing here is built. The owner
said: only the Slint window goes to Android (the page and the terminal do
not); on a phone Scour is a helper launcher as well as a file search; every
choice below is a setting with a default; and only current Android — no old
versions, no old devices. The picture is the mock,
https://claude.ai/artifact/Qbqsq9kxYtBgGZkrBPnZMM — each default screen with
its option beside it, and the settings page. This file is what it would take.
§8 is the settings and their defaults.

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
- **Documents are read by a program of their own, as on the desktop.** PDF,
  legacy Office and e-mail go to `scour-extractor`, which the APK carries as
  `lib/<abi>/libscour_extractor.so` — `nativeLibraryDir` is the one folder an
  app may run a file from, and the manifest's `extractNativeLibs="true"` puts
  it on disk (the main library with it: about 45 MB more on the phone). The
  host names it to the service (`scourd::name_extractor`) before starting it.
  It is held to 2 GB of written memory (`RLIMIT_DATA`), not of address space
  as on Linux: Android's allocator, Scudo, reserves 8 GB of address space
  before the first allocation, and under `RLIMIT_AS` every start aborted. It
  is a child process, so Android 12's phantom-process limit applies to it;
  the pool starts one again when it dies.
- **The face still does not link the engine.** A new host crate,
  `apps/scour-android` (`cdylib`, `android_main`), is the wiring for both
  halves, as `scourd/src/wire.rs` is today: it starts the service on its
  threads, then the face, and the face talks to it over `scour-client` like
  every other face. `apps/scourd/tests/layers.rs` gains one row for it. For
  that, `scourd` becomes a library with a thin `main.rs`.
- **The index lives while the app does.** Android stops a process it does
  not see; the index is on disk (memory-mapped), so the next start opens it
  and reconciles (§3). In the background it is kept current only as §3's
  last part says: a job while charging by default, a lasting notification
  if the person chooses "always".
- **Two ways in, one service.** The activity calls `android_main`; the
  charging job, the "always" service and the Quick Settings tile are Java
  classes Android starts without it (§6). The host library therefore exports
  a second, JNI entry beside `android_main` — "reconcile now", "serve" — and
  keeps one service per process, whichever door started it.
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
| activity | `android.app.NativeActivity` or a subclass; no Gradle needed for that. As built (7 December): `Scour.java`, a subclass that holds the report of a new surface's first redraw until the library has drawn on it (`scour_device::drawn`, at most 1.5 s). Without it the system took its start screen away while the surface was empty, and HyperOS's launcher icon, grown to the window, showed for ~260 ms. The manifest keeps `android.app.NativeActivity` as an alias, so home-screen shortcuts made before still open it; NativeActivity reads `android.app.lib_name` from the component it was started by, so the alias carries it too |
| lowest Android | Slint's floor is API 26; **Scour's is 30 (Android 11), aimed at 37** — next part |
| renderer | **Skia only**. The Android backend depends on `i-slint-renderer-skia` and creates `SkiaRenderer` itself; the software renderer the desktop chose is not offered there |
| build | `cargo-apk`, `cargo-apk2`, xbuild (from git; the crates.io 0.2.0 is stale), or `cargo-ndk` inside a Gradle project — the last one, since the defaults need Java classes (§6). The Skia build wants clang on the host; Slint's prebuilt Skia needs NDK r30 or newer, else `FORCE_SKIA_BUILD=1`: with r28.2 the APK built and the activity died at `dlopen`, `_ZNSt6__ndk113__hash_memoryEPKvm` missing from that libc++. The library is linked against the floor (API 30). This machine has the SDK (platforms up to 37), NDK r27, r28.2 and r30, `cargo-ndk`, `adb`, an emulator and the Android Rust targets |
| Java | the backend compiles one Java file of its own at build time (`javac` + `d8` from the SDK) and loads it: the keyboard, the selection handles and their menu, insets, dark mode, font scale, Back |

What the window can use, all in 1.19.1 (`builtin_elements.rs`):

- `Window.safe-area-insets`, `virtual-keyboard-position`,
  `virtual-keyboard-size` — the query bar sits above the keyboard (mock 1A,
  the default) and nothing is put under the status or gesture bar. Slint 1.15
  reworked both; edge-to-edge (next part) makes them compulsory.
- `TextInput.input-method-hints`, and **`preedit-text`**, out, marked
  internal and undocumented. It matters: the window draws its own query lines
  over an invisible `TextInput` (`scour_ui::wrap`), and a Turkish keyboard
  holds the word being typed as a composition, outside `text`, until a space.
  Unless the drawn line shows `preedit-text` at the caret, "rapor" stays
  invisible until it is finished. First thing to try on a phone (§9, step 0).

### Android 11 and later

The owner's rule, revised on 5 December 2026: Android 16 as the floor reaches
too few phones. The floor is set by the one thing the design cannot do
without — reading the storage whole — and that begins in Android 11.

| | |
|---|---|
| `minSdk` | **30**, Android 11 (September 2020): All files access (`MANAGE_EXTERNAL_STORAGE`), MediaStore's generation column, `createTrashRequest` |
| `targetSdk` | **37**, Android 17 — stable since 16 June 2026; its September update is 37.1. Play has required target 36 for new apps and updates since 31 August 2026 and has set no date for 37 |
| why not lower | Android 8–10 read the storage through `READ_EXTERNAL_STORAGE` and `requestLegacyExternalStorage`, a second path to write and keep: not written |
| NDK | r30 (`30.0.16248370`), which Slint's prebuilt Skia needs; the library is linked at `-P 30` |

What newer versions add is asked for by version, and an older phone goes
without it or gets the plainer thing:

| from | what | on an older phone |
|---|---|---|
| 12 (31) | the app's splash screen API; exact alarms ask | the activity's own first frame |
| 13 (33) | the notification permission (asked before the "always" service); asking to add the tile (`StatusBarManager.requestAddTileService`); predictive Back (`OnBackInvokedCallback`) | notifications need no asking; the tile is added by hand from Quick Settings; Back is the key event |
| 14 (34) | the `specialUse` foreground service type ("always") | a foreground service without a type |
| 15 (35) | edge to edge by default | the window asks for it itself; insets are read the same way |

Everything else Scour uses is there from 11 on: listing launcher activities
(`<queries>`), `getCategoryTitle` (26), `JobScheduler` with a content trigger
(24), `StorageManager.getStorageVolumes` and `StorageVolume.getDirectory`
(30), the share sheet, `ACTION_VIEW` on a MediaStore address.

What the new versions ask of the app:

- **16 KB pages.** Native libraries aligned to 16 KB, required by Play since
  November 2025 for targets 15 and up; NDK r28 and later link that way by
  default. Checked on the APK (`zipalign -c -P 16`), in `scripts/check` once
  there is an APK.
- **Edge to edge.** Target 35 made it the default and target 36 removed the
  way out: the window is drawn under the status bar and the gesture bar, and
  the insets keep the query bar and the list out of them.
- **Predictive Back.** On by default for target 36: `onBackPressed` and the
  Back key event are no longer delivered, `OnBackInvokedCallback` is. Slint's
  Java helper registers one (`onBackInvoked`); §9's step 0 checks that it reaches
  the window and that Back closes in order — the sheet, then selection, then
  the query, then the app.
- **A back gesture is a touch first.** The finger put down at the screen's
  edge reaches the app, and the system cancels it once it reads the swipe.
  Slint 1.19.1 ended a cancelled touch with a release, which tapped whatever
  was under the finger: the folder's ⋮ (its menu opened as the folder went
  up), a row. Slint fixed it after 1.19.1 (slint-ui/slint #14881);
  `scripts/android-apk` lays that change, `apps/scour-android/slint-touch-cancel.diff`,
  over the phone's build until a Slint that has it.
- **The keyboard's first frame.** As the keyboard starts to open, Android
  gives the decor's insets listener where the animation will end before the
  animation's first frame. Slint 1.19.1 sent both on: the window was drawn
  once with the keyboard's whole height, the content a keyboard's height up
  for a frame, then from nothing as the keyboard rose (7 December).
  `apps/scour-android/slint-ime-animation.diff`, laid over the Android
  backend by the same script, sends the keyboard as the animation last drew
  it while one runs. Measured after it, by screen recording, the content
  moves one way only, opening and closing.
- **Skia's GPU cache.** Slint 1.19.1 never sets its limit and nothing
  purges it, so Skia keeps what no frame draws with up to its default,
  256 MB, and on a phone that is RAM: a photo's preview is a texture the
  screen's size, 12.6 MB on the POCO. `apps/scour-android/slint-gpu-cache.diff`
  lets go of what no frame drew with for five seconds and keeps the rest to
  24 MB: the cache goes from 18.1 back to 5.5 MB five seconds after a
  preview closes (7 December). Tried and dropped the same day: a window
  without a depth and stencil buffer (glutin asks 24 + 8 bits by default).
  The screens drew the same, pixel for pixel, but the POCO's driver never
  allocated the buffer Skia did not use, so nothing was saved.
- **Java's garbage, collected by hand.** The system's thumbnail and decoders
  leave bitmaps behind, a screen's size after a preview, ~10 MB after a
  screen of new photo thumbnails; a Java heap of 4 MB would not collect for
  a long while. The app asks for a collection when new thumbnails are made,
  when a preview closes and when it goes to the background
  (`scour_device::collect`): Java's bitmaps 17.6 MB -> 5.0 MB.
- **Large screens (target 37).** On a screen 600 dp or wider the app can no
  longer refuse resizing, orientation or aspect ratio: tablets, foldables and
  landscape get the window too. The phone layout widened is enough for a
  first version.
- **Turning sideways** (setting, §8 row 17). A phone stays upright: the
  owner (7 December) wants no sideways phone, but a tablet or an opened
  foldable may turn. `Scour.java` decides it: `smallestScreenWidthDp` of 600
  and more is a large screen, read again when the configuration changes, so
  a foldable opened turns and closed stands up. It reads `turn=` from
  `phone.conf` itself, before the window, so the window never starts on its
  side to be turned back; the settings page tells it a change
  (`scour_device::set_turning`). A wide film on the whole screen turns it
  whatever the setting (`set_landscape`, now the activity's `film`), and
  back to the setting after.
- **Notifications counted on icons** (setting, §8 row 18). The number of
  notifications an application has waiting, on its icon, as launchers show
  it (owner, 7 December). Android tells it only to a notification listener
  the person allows in the system's settings: `Bell.java`, which counts and
  reads no notification's words — a group's summary, what runs on (music,
  navigation, a download) and what the application's channel keeps off its
  icon are left out; `Notification.number` counts, else one. The channel's
  own choice, not the ranking's `canShowBadge`, which also carries the
  system's switch for its own launcher's dots: off on HyperOS, and with it
  every notification was left out. A listener the system
  keeps bound keeps its process alive, and the library's memory with it,
  for as long as the phone is on; so it is bound only while the window
  shows (`requestRebind` on start, `requestUnbind` on stop) and lets itself
  go if the system binds it with no window there. `requestRebind` only
  undoes `requestUnbind`: HyperOS refuses to bind a listener whose
  application it may not start (`AutoStartManagerService: Reject service`,
  at the phone's start, after a force stop or an update), and that one is
  neither bound nor let go of, so the call did nothing and the numbers
  never came back. If no listener is bound a second after the window
  shows, the component is switched off and on, and the system binds it
  again while the window is there. Each change reaches the
  library through `Scour.rung`, a native method bound when the window
  starts (`scour_device::on_bells`); the numbers in sight change in place.
  The phone app's missed calls are counted apart, by the category the
  system gives their notification (`missed_call`), whatever its channel
  says of icons: a summary's number or its calls', the larger (§10). So
  are the messages the messaging app the person chose says wait
  (`Telephony.Sms.getDefaultSmsPackage`), its own notices — a progress, a
  service, a promotion — left out.
  The picker, a process of its own, lists no applications and counts none.
- **Icons read by Scour, not by Slint.** `Image::load_from_path` keeps each
  picture it loads in Slint's own cache for the life of the process, and
  the texture drawn from it; after the whole list was left, 6.9 MB of icons
  stayed there (heapprofd, 7 December). `apps.rs` reads the PNG itself with
  the decoder Slint uses, so what the list lets go of is gone: 12 MB less
  after the list was opened three times (PSS 106.7 against 118.8; malloc
  6.5, GL 5), and no slower — 26–41 ms for the 152 icons either way, as
  Slint's cache, smaller than the list, kept none for the next opening.
- Android 17 also gates the local network behind `ACCESS_LOCAL_NETWORK` and
  turns on certificate transparency by default; Scour uses neither the LAN
  nor a private certificate (the update check is HTTPS to GitHub).

### What the desktop keeps to itself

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
and date), 60 dp; the sidebar's kinds become a rail of chips beside the query;
the right-click menu becomes a sheet. With the query at the bottom (the
default) the list is anchored to it: the best row, and the most-started
application, sit just above the query, under the thumb, and the list grows
upwards.

---

## 3. Where the index comes from

### What Android lets an app read

On Android 11 and later there is one table, and it is the settings'
"Access" section (mock 4A, first start 4B):

| Access (setting) | Android permission | what is indexed |
|---|---|---|
| **All files** (default) | **`MANAGE_EXTERNAL_STORAGE`** ("All files access", a switch the person turns on in a system page) | everything under `/storage/emulated/0` and SD cards by path, **except `Android/data` and `Android/obb`** |
| Media only | `READ_MEDIA_IMAGES/VIDEO/AUDIO` | pictures, video, sound; no documents. The person may grant only *some* photos |
| No files | none | applications only; Scour is the helper launcher alone |

For a file search only All files access is the product: without it there are
no PDFs, no Download, no WhatsApp documents. Changing the setting opens
Android's own page; the setting shows what Android says, it does not store a
wish of its own. Google Play allows All files access for apps whose core
purpose is on-device file search, after a declaration form and a review;
outside Play (GitHub, F-Droid, first — §8) it is the person's switch alone.
With media only, what the walk sees through the permission, against what
MediaStore lists, is to be measured.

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
  As built (7 December): the generation is the walk's pulse
  (`scour_device::media_generation`, `Source::pulse_lasts`). Measured on a
  POCO with `content call --method get_generation`: it survives a restart and
  moves on a create (+1), a rename (+2) and a delete (+3), not on a write
  appended to a file in place. A start whose generation reads what the last
  kept walk began at does not walk (`walked-pulses` beside the index); after
  that a moved generation walks, and the safety walk every half hour catches
  the appends it does not count. Before, the storage was walked whole at
  every start and once a minute, to find nothing new 59 times in 60.
- **Not SAF.** The Storage Access Framework asks a content provider over
  binder for every folder, cannot be granted the root of internal storage or
  `Download` since Android 11, and is for "this one folder", not for an index.

### Kept current: while open and charging, or always

The setting (Index › Kept current) has two answers:

- **While open and while charging** (default). Open: inotify and the
  generation, as above. Closed: a `JobService` scheduled with
  `setRequiresCharging(true)`, and a content trigger on MediaStore's files
  address (`addTriggerContentUri`) so a charging phone catches up soon after
  something changes. A job is given minutes, not hours: the reconciliation
  must stop when asked (`onStopJob`) and pick up where it stopped. No
  notification, no permission.
- **Always.** A foreground service with a lasting notification (and the
  notification permission). Not the `dataSync` type: since Android 15 it is
  stopped after six hours in any 24 (`Service.onTimeout`) and cannot start
  from `BOOT_COMPLETED`. The `specialUse` type has neither limit; Play asks
  for a written reason, outside Play it is the person's choice. Idle inotify
  watches cost nothing; the cost is the walk after a restart, and the battery
  page will say so.

Both are Java classes Android starts by name (§6), entering the service
through the host's JNI door (§1).

---

## 4. Applications: listing and starting

`scour-apps` keeps its signature; Android is one more `os` module,
`crates/scour-apps/src/android.rs`. Matching and order stay in
`scour_ui::apps`, so the phone answers as the desktop does.

| `scour-apps` | Android |
|---|---|
| `installed()` | `PackageManager.queryIntentActivities(Intent(MAIN).addCategory(LAUNCHER), 0)`, or `LauncherApps.getActivityList(null, user)` for each profile (work profile apps badged) |
| `App.id` | `package/activity`, the component name: stable, and what `Runs` counts by |
| `App.name` | `ResolveInfo.loadLabel(pm)`, in the phone's language. As built (7 December): kept in the cache's `app-names` with the APK it was read from (`ApplicationInfo.sourceDir`, new at every update) and the language and system build it was read in. A start reads again only what was installed or updated since: 155 applications in 27–53 ms, not 529, and no APK's resources opened. An updated application's icon is drawn again |
| `App.generic` | `ApplicationInfo.getCategoryTitle(ctx, category)` (API 26): "Productivity", "Audio"… Many apps declare none: their side line is left blank by default, "Application" by setting (§8, 6). The desktop's `scour_ui::apps::about` keeps its rule; the blank is the phone face's |
| `App.also` | the package name; the label in English where cheap |
| `App.icon` | `loadIcon` / `getBadgedIcon` → `Drawable` drawn into a `Bitmap` → RGBA bytes → `slint::SharedPixelBuffer`. Not a path: `App.icon` gains a pixels arm, or the face asks by id |
| `App.from` | `Installed`; a work-profile app says so; `Flatpak`/`Snap`/`Store` never occur |
| `start` | `Intent` with the component, `FLAG_ACTIVITY_NEW_TASK`, `context.startActivity` — or `LauncherApps.startMainActivity` for another profile |
| `actions` | app shortcuts (`LauncherApps.getShortcuts`, the manifest's and the dynamic, six at most) are given only to the default home app: `scour_apps::shortcuts` is `None` while Scour is a helper and the list once the person makes it the home app (`hasShortcutHostPermission` says which); `declares_shortcuts` reads the manifest's `android.app.shortcuts` meta-data, which needs no permission (§11, C3) |
| `Freshness` | no folder to watch: `PackageManager.getChangedPackages(sequence)` (API 26) says whether anything was installed or removed since the last reading |
| `portable()` | `None`: an `.apk` in the index is a file, opened by the system's installer like any file |
| `Runs` | `runs.tsv` beside the index, as now (once §1's `HOME` is set) |
| `first_installed()` | `PackageManager.getInstalledPackages(0)` → each `PackageInfo.firstInstallTime`, by package: one question for every application, not one each. Empty on the desktop, which does not ask |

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
| Share — the strip's first action by default | `ACTION_SEND`, `ACTION_SEND_MULTIPLE` for a selection — the system's share sheet |
| the strip's "File", by setting (§8, 8) | the desktop's copy-the-file: `ClipData.newUri` with the `content://` address on the clipboard; few apps paste it, hence not the default |
| Copy the path / name | `ClipboardManager` over JNI; `scour-clip` (a subprocess) does not apply |
| Move to trash | `MediaStore.createTrashRequest` (Android 11+): the system asks, keeps it 30 days. `scour-trash`'s freedesktop trash does not apply |
| Delete permanently…, Rename… | `std::fs` with All files access, then `MediaScannerConnection.scanFile` so the gallery agrees |
| Open its folder | by default the folder is listed in Scour itself (a query on that path, Back returns). By setting (§8, 9) a `DocumentsContract` address handed to the system's Files app — no standard intent opens a folder there; it works on many phones, not all |
| Select (the sheet's head) | selection mode: the query bar becomes the selection bar — share, copy the paths, trash, more; a long press opens selection directly by setting (§8, 7) |
| Drag as a file, Export CSV | not on a phone: the menu table's `except` gains the face |
| Play, preview a PDF | in Scour's preview: `MediaPlayer` for the sound and the time, a surfaceless `MediaCodec` for the pictures, drawn by the window (§8, the preview); the system's player via `ACTION_VIEW` where the decoder hands no frames over. `android.graphics.pdf.PdfRenderer` draws PDF pages and stretches of them, and searches their words (API 35) where the desktop runs Poppler |

---

## 6. A Gradle project from the first step

A NativeActivity APK built by `cargo-apk` or xbuild needs no Java of ours —
but the defaults do. Anything Android starts by class name needs a Java (or
Kotlin) class in the APK's `classes.dex` and its manifest:

| default (§8) | what Android needs |
|---|---|
| Quick Settings tile, on | a `TileService`; `StatusBarManager.requestAddTileService` asks the person to place it; a tap starts the activity (`startActivityAndCollapse` with a `PendingIntent`) |
| home-screen shortcut, on | no class: `ShortcutManager.requestPinShortcut` with an intent to the activity; the launcher asks the person |
| kept current while charging | a `JobService` (§3) |
| "always", by setting | a foreground `Service`, `specialUse` (§3) |
| home app, by setting | no class: a `HOME` intent filter on the activity, and `RoleManager.createRequestRoleIntent(ROLE_HOME)`; Android asks |
| a file MediaStore does not know | a `ContentProvider` of ours (or `FileProvider`) to hand out a `content://` address |

So the APK is a small Gradle project around the Rust library from step 0,
built with `cargo-ndk` (installed here) — the activity is still
`NativeActivity`, the Java is these few classes and the JNI door of §1.
`cargo-apk` and xbuild stay useful for a quick window, not for the product.

The 16 KB alignment of §2 is checked on every APK the project builds.

---

## 7. What moves, what does not

Measured on this machine, 5 December 2026, with nothing changed:
`derle cargo ndk -t arm64-v8a -P 30 check --keep-going -p …`, the target
directory under `/var/tmp` (removed after). API 30, the floor. **Every crate the service and a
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
| `scour-trash`, `scour-openers`, `scour-thumbs` | yes | freedesktop's trash, desktop entries, the XDG thumbnail cache: none exists there; MediaStore instead (§5). `scour_thumbs::kept` is the exception, as built 7 December: the rows' pictures are kept in the app's cache as WebPs (`scour_device::webp`), by path, size and change time, 48 MiB at most, those read least lately going first; one that could not be made is not tried again for a day. A start reads them back rather than making them again (27 of 27 on the test phone) |
| `scour-preview` | yes | as it is; PDF pages through `PdfRenderer` |
| `scour-update` | yes | runs `curl`, which Android does not have: off, or the store updates |
| `scour-launch` | yes | unused: the service is a thread |
| `scour-gui` | **no** | `rfd` (file dialogs) has no Android arm, and winit's `android-activity` wants a feature chosen. The mobile face is a new crate on Slint's Android backend, not this one |

Not tried: `scour-media` (GStreamer by `dlopen`: would find nothing; the
system's player plays instead), `scour-clip`, `scour-hotkey`, `scour-sendto`
(none apply), and `scour-drag`, which already leaves Android out.

---

## 8. Settings and their defaults

The owner's answer: every choice is a setting, the defaults are these, and he
changes what he wants. The mock shows each default screen with its option
beside it, and the settings page (4A) in the desktop page's words and layout:
a heading and a lead line per section, a card of rows, a segmented choice
under each, "changes apply at once; nothing to save".

They live in the service's settings like the rest, in one table the desktop
faces ignore. The ones that are Android's own state — access, the tile, the
shortcut, the home role — are read from Android and changed by asking it, not
stored.

| # | setting (section) | default | the other answer | mock |
|---|---|---|---|---|
| 1 | Query bar (List) | at the bottom, above the keyboard; the list anchored to it | on top, as the desktop | 1A / 1B |
| 2 | Paths (List) | short: `Dahili/…`, `SD/…` | in full, `/storage/emulated/0/…` | all screens |
| 3 | A tap on a file (List) | opens it in the system's app | Scour's preview, full screen | — |
| 4 | Plain words (Applications) | a strip of four icons, just above the query | three rows; or none | 2A / 2B |
| 5 | `app:` alone (Applications) | a grid | a list | 2C / 2D |
| 6 | No category (Applications) | the side line left blank | "Application", as the desktop | 2D |
| 7 | A long press (Long press) | the action sheet, with "Select" at its head | selection mode directly | 3A / 3B |
| 8 | First short action (Long press) | Share | File, the desktop's copy | 3A |
| 9 | Open its folder (Long press) | listed in Scour | the system's Files app | — |
| 10 | Access (Access) | all files; first start leads with it | media only; no files | 4B, 4A |
| 11 | Reaching Scour (Reaching Scour) | helper launcher: Quick Settings tile and home-screen shortcut on | being the home app, off by default | 4A |
| 12 | Kept current (Index) | while open and while charging | always, with a lasting notification (`specialUse`, §3) | 4A |
| 15 | Search contacts (Contacts) | off: the address book is not read | on: people beside the files; Android asks first (§10) | — |
| 16 | The order `app:` lists in (Applications) | by name, A to Z in the reader's alphabet | the newest installed first | — |
| 17 | Turning sideways (List) | on a large screen only (600 dp and wider: a tablet, a foldable opened); a phone stays upright | never; always | — |
| 18 | Notifications counted on icons (Applications) | on, once Android allows the listener; nothing counted before | off: the listener is let go of | — |
| 19 | Missed calls (Applications) | how many, from the phone app's notification, with the listener of 18 | who called, from the call log, a permission Android asks on that choice (§10); off | — |
| 20 | Unread messages (Applications) | how many, from the messaging app's notification, with the listener of 18 | who wrote, from the phone's messages — sender and time, never the words — a permission Android asks on that choice (§10); off | — |
| 21 | Whose files a search shows (first on the page) | the whole system | my files: without `Android/data`, `Android/obb`, thumbnails and caches | — |
| — | Theme, language (Appearance) | the phone's | light, dark; Turkish, English | 4C |

Decided, and not settings:

- **13 · Publishing.** GitHub releases and F-Droid first; Google Play later,
  with the All files access declaration and its review (and a reason for
  `specialUse` if "always" stays). F-Droid builds from source and does not
  take downloaded binaries: rust-skia's prebuilt Skia is one, so its recipe
  builds Skia itself (`FORCE_SKIA_BUILD=1`) — slow, to be tried on their build
  server early.
- **14 · Android.** Android 11 (API 30) and later, aimed at 17 (API 37); §2. Was 16 until 5 December 2026: too few phones have it.

Chosen without asking, for the owner to change (5 December 2026):

- **The capsules under the query**, the desktop's kind rail for a thumb, in
  this order: Search inside, Document, Image, Video, Audio, Archive, Folder,
  Extension (`capsules.rs`). Each writes the desktop's own term into the
  query — `content:`, `kind:doc`, `ext:pdf;docx` — so the service is the
  same; a kind replaces another kind, Search inside takes the plain words
  down into the content row and back. Extension opens a sheet of sixteen chips
  (pdf docx xlsx pptx · txt jpg png heic · mp4 mp3 m4a zip · apk epub csv
  odt), several at once.
- **My files, or the whole system** (22 December 2026): the desktop's switch
  as one capsule, "My files", between the "+" and the kinds, lit for one's
  own; it stays in sight while the others scroll, as it is what every search
  shows and not a filter of this one. The status line then says what is left
  out ("3 found · 9 in the whole system") in the time's place, and where none
  of one's own is found a row says so, a tap away from the rest. The phone's
  file keeps it (`reach`), the service's `reach` is told at each start and at
  each change and does the sifting (`scour_core::own`).
- **A row found inside a file** shows the first line found under its folder,
  the last 16 characters before the find and the find on the desktop's mark;
  the rows are asked again every 400 ms while the service reads, for
  90 s at most.
- **The first screen** (`welcome.rs`) says what Scour does, asks for all
  files access with one button (the app's own system page, or the list of
  apps where the phone's page is another's, as HyperOS's is), says plainly
  that the network is used for web suggestions alone and that they are off
  until turned on, says what is read and what cannot be (Android/data,
  Android/obb), and offers five
  queries to try. Up at every start until it is closed once with access
  given; from the settings ("How Scour works") after that.
- **The status line** between the files and the query: found and what it
  cost (`2 found · 7.2 ms`), the index's size and a scan's progress on the
  empty query, "No access to files · Allow" in the warning colour without
  access. The service is asked every 2 s. Its right end is the order, a tap
  each: Modified ↓, Name ↑, Size ↓ (setting `sort`, default Modified), then
  the file manager and ⋯: what is not the search stays off the search's
  row. While files are read inside, it says how far ("reading inside: 64 /
  1,772 files"); once ended, how long and what the kept text saved. The
  order is offered only over a list to put in order — files found, or
  every application — and its place, 88 px at least, stays empty
  otherwise, so nothing beside it moves.
- **An answer first** (owner, 6 December: "Hesaplama ya da arama numara
  girince değişme tarihi filan saçma"). A query that is a question the
  phone answers whole (`answers::asked`) makes the screen about the answer:
  - A sum or a timer asks for no file. The status line says only what it
    is ("Calculation", "Timer"), and the answer stands nearest the thumb:
    the sum's result written large (28 px) over the sum as typed, a tap
    copying it; "Set a 5 min timer" ("5 dakikalık sayaç kur", one msgid per
    set of units so the last takes its ending).
  - A phone number, an address, a settings page's word written whole:
    the answer row nearest the thumb, the people the number names above
    it, the files above them under "Files found", the status line its name
    and the files' count alone. A settings word only begun searches as any
    word, its pages offered at the bottom all the same.
  - **The best lowest, everywhere** (owner, 8 December: "rehberde en iyi
    eşleşme en alta gelsin, genel olarak aramada hep öyle olsun"): the
    files, the people a query names and `contact:`'s list, the callers
    waiting and the settings pages each put their best row nearest the
    query, under the thumb, the rest above it.
  - The answers are a list of their own under the people (`answers`), the
    web's rows and suggestions staying with the files; a tap's index runs
    across both. A number written with dashes is dialled, not taken away.
- **The rows above the keyboard** (owner, 5 December: the field was full of
  buttons, the content row's words sat high): the name field has the whole
  width, the × in a 48 px column at the right edge and the content row's ×
  under it; the content row is one line as tall as the name field's
  (48 px), its reading button beside the ×; "+" heads the capsule strip
  and stays while the strip scrolls. Status 32 + name 48 + content 48 +
  capsules 40 = 168 px, was 34 + 56 + 60 + 46 = 196; without the content
  row 120, was 136. Two thirds was asked; the 48 dp a finger needs for the
  ×s holds it there. The field takes the rest of its row, never its text's
  measured width alone: typed with Gboard, the text once stood clipped to a
  sliver of its first letter (not reproduced since).
- **The apps strip** (owner, 5 December: "the icons could be a little
  smaller"): a tile 66 px high, was 87; the icon 40 px, was 48, its corner
  12; the name 11.5 px, was 12.5; the strip 80 px, was 104. The tile is
  wider than 48 and as high, so a finger's 48 dp holds.
- **The file rows** (owner, 5 December: "make the rows and their icons
  lower in the recent list", about one and a half times as many on a
  screen): a row 40 px, was 60; with a fill bar 46; with a found line 58,
  was 80. The icon's box 32 px, was 44, its corner 6; the drawn kind 24 ×
  28; the name 14 px, was 15, the line under it 12, was 12.5, one pixel
  between them, was three. Two lines stay. One component (`FileItem`): the
  found list and the file manager change with the recent list.
- **Every application** (owner, 5 December: "show the applications, by name
  and if possible by install order; all of them must be visible"). `app:`
  lists every one the words leave, with no limit: the desktop's 60
  (`scour_ui::apps::ONLY`) is the desktop's. A grid of four, the first row
  under the thumb as before, each tile the strip's. The status line says how
  many ("143 applications") and its word is the order, a tap each:
  **Name ↑**, A to Z in the reader's alphabet (in Turkish ç after c, ı
  before i, as the alphabet has them; elsewhere a mark weighs nothing), or
  **Installed ↓**, the newest first (`firstInstallTime`; a system app's is
  the phone's first day). Kept as `app-sort` (§8, 16), name by default: a
  drawer of a hundred and more is looked through for a name, and the most
  used are already in the strip. Reached three ways: typing `app:`; "+" →
  "Applications", which puts `app:` before the words and a second tap takes
  it out; and on the empty query the strip's last tile, "All apps" (four
  squares), there whether anything was started from Scour or not, so the
  strip holds three started applications, was four. A long press: Open, App
  info, Uninstall (the system's own window asks; `REQUEST_DELETE_PACKAGES`).
- **Sections and the letter bar** (owner, 5 December: "a letter bar on the
  right, as application lists always have; and cut by letter, section by
  section"). By name, each letter is a section: a head (the letter, 13 px,
  a hairline over it) and its rows of four, the grid starting again in each,
  so a letter's last row may be short. The order stays bottom up: A's
  section lowest, under the thumb, its first row lowest. Turkish gives Ç, Ğ,
  I, İ, Ö, Ş and Ü sections of their own; whatever starts with no letter is
  `#`, below A. Down the right edge, 28 px the grid leaves it, the letters
  that have a section — A at the bottom, as the grid has them, none for a
  letter with no application. A press goes to the letter, a slide goes
  letter by letter, and while the finger is down the letter stands large
  beside it; nothing moves by itself. Going to a letter puts its section's
  first row at the bottom of the grid, where A's is. Where a section
  begins is counted in Rust from the grid's own heights (head 30, row 66,
  gap 4), held by a test. By install, sections by how long ago —
  "Last 7 days", "Last 30 days", "Last year", "Earlier" — and no bar: an
  install order is looked through for what came lately, and four sections
  need no index.
- **The empty query** shows the disks and how full, then the newest files
  (`file: !path:/.`, hidden ones left out), asked again as the index changes.
- **A found row's tap** shows its preview (setting `tap`, default preview;
  "Open" opens it as before); the icon previews either way; a folder opens in
  the file manager either way. The preview (`peek.rs`, `ui/preview.slint`):
  - **The head**: the name, the query's word in it marked; the short folder;
    which of the files found it is; ⓘ. Under it the summary line, and for a
    `content:` search the finds bar: the word, `3 / 12`, up and down.
  - **A photo** fills the body at the screen's sharpness. The list's small
    picture shows at once and the decoded one replaces it — no fade.
    `ThumbnailUtils` was the first way and is why photos were soft: for a
    JPEG it hands back the ~160 px picture EXIF carries. Now
    `BitmapRegionDecoder` (`BitmapFactory` where it cannot, a GIF, an AVIF)
    with `inSampleSize`, the power of two that keeps the decoded photo no
    smaller than the screen; EXIF's turn is made in Rust
    (`scour_device::Stored`, `Picture::oriented`). HEIF, WebP and AVIF are
    the system's decoders'. Pinch (`ScaleRotateGestureHandler`, 1–8×),
    double-tap (2.5× where tapped, and back; counted by hand, `Taps` in
    `ui/preview.slint`, as Slint gives a touch no click count and
    `double-clicked` never comes on a phone) and drag; when a zoom settles
    the stretch in sight is decoded again from the file at the screen's
    pixels and laid over it, so a 50 MP photo is sharp at 8× and never
    whole in memory.
  - **A film plays here.** The system's `MediaPlayer` plays the sound and
    keeps the time, with no surface; the pictures are decoded on a thread of
    their own by a `MediaCodec` with no surface either (`MediaExtractor`
    feeds it), read through `getOutputImage` as plain YUV 4:2:0, turned to
    RGBA in Rust at 1280 px (1920 on the whole screen), turned as the film
    asks, and handed to the window when the player's time reaches them — a
    frame more than 60 ms late is dropped. A seek flushes the codec and
    decodes forward to the new place. A film with no sound keeps its own
    clock. Why not the player's own pictures through an `ImageReader`: on a
    MediaTek phone (`c2.mtk.avc.decoder`) the reader is handed the decoder's
    own compressed layout (format `0x7F000010`) labelled as plain NV12, and
    every frame reads as green noise; a codec with no surface must give
    plain YUV. Why not the others: a `SurfaceView` needs a Java class and a
    view over Slint's; a GL texture needs Slint's renderer opened up. The
    controls are Slint's: play/pause, the bar dragged, where and how long,
    the sound off, the whole screen (turned on its side when the film is
    wider than tall). The first picture is a frame the system's reader
    decodes at 1280 px, not the list's: a second in, or at a tenth and then
    a quarter of the film when that one is dark — fewer than eight in a
    sample of one pixel in sixty-four lit past near black — as a feature
    opens on black. It stands until the film is played or moved; the
    player's own first frame, decoded at the start, was drawn over it and
    a 4K feature showed a black box (7 December). A film that plays two and a half
    seconds without a frame says so, with the system's player a press away.
    It pauses when the app is not the one in front. The frame, the bar and
    the lines stand in the middle of the body; a film taller than wide is
    as tall as the bar and the lines leave (held to 62% of the body, it
    stood at the top with a third of the screen empty under it).
  - **A sound** plays with the same player: its cover, its tags, the bar.
  - **Text** (and what the service reads as text: docx, md, srt, eml) opens
    on the first find, every line with one marked, the one stepped to edged.
    A pinch makes the letters larger or smaller (0.8–3×, kept from file to
    file), a double-tap 1.6× and back, the line under the fingers kept under
    them.
  - **A PDF** is laid out whole (to 150 pages) from the pages' sizes; pages
    are drawn as they come near and let go when far. A pill says the page in
    sight, a rail of small pages under it jumps to one, follows the page in
    sight and marks those with a find. A pinch (1–5×) or a double-tap (2.5×
    where tapped, and back) zooms the pages where they are: pages, margins
    and gaps grow alike, so the spot under the fingers stays under them, and
    the list scrolls both ways. A quarter second after the view stops, the
    stretch of each page in sight is drawn again at the screen's pixels
    (`PdfRenderer` with a matrix) and laid over the page; back at the
    screen's width those are let go. A `content:`
    search's words are found by the renderer itself
    (`PdfRenderer.Page.searchText`, Android 15): it opens on the first, each
    boxed on its page, the one stepped to edged — what the desktop's
    pdftotext-boxes proposal wanted, from what the page draws.
  - **ⓘ, or a swipe up** on a picture, a film or a sound, opens the facts
    over it: what the kind says of itself (a photo's date taken, camera,
    resolution, exposure and place — a press opens the map; a film's length,
    resolution, codecs, frame and bit rate, date and place; a sound's tags;
    a PDF's pages, title and author) above the file's own (path, kind,
    size, dates).
  - **The bar at the bottom**: Open, Open with, Share, Show in folder,
    Delete, and `⋯` the whole menu (a folder: Open, Search here, Copy path,
    Show in folder, Delete). On what stands still — a picture, a film, a
    sound, facts that fit — a swipe sideways is the next or previous file
    found, down back to the list. What scrolls — text, pages, a long list
    of facts — takes no swipes: Slint's `SwipeGestureHandler` claims a move
    whose sideways part is half its downward one, and it sits over the
    scrolling, so a thumb's slant while reading, or the rail scrolled
    sideways, opened another file. There the `‹ ›` at the top go from file
    to file, and the rail is laid outside the swipe's reach. Anything long
    has a bar at its right edge, always drawn: its thumb is its share of the
    whole, and dragged it goes anywhere in the file at once. Back goes out
    one layer at a time: the whole screen, the facts, the preview.
- **A long press** opens the desktop's menu (`scour_ui::menu`), what a phone
  can do of it: Open, Open with…, Open its folder, Search this folder, Search
  the same kind, Copy the path, Copy the name, Send to…, Details, Rename…,
  Move to trash.
- **Rows** say the volume short ("Internal", "SD card"), the size, and how
  long ago the file changed in the desktop list's words; a picture of the
  file (image, video frame, cover, a PDF page's head) replaces the kind's
  icon once the system has made it, 144 px, kept for 400 files.
- **Capsules in the query field** (`field.rs`, `ui/query.slint`). A filter
  written whole is drawn as a capsule. The capsule shows the desktop's
  picture for its field (folder, clock, shapes, tag, size, the reading
  page), its value in words ("PDF", "Görsel", "son 7 gün", "Download"), and
  a ×. Its colour is the query palette's class: filter, reads inside files,
  excluded, not readable yet. Plain words stay words. A term settles when a
  space follows it.
  - The filter being written holds the field inside its capsule, and `:.`
    opens the extension's capsule at once. `content:` goes down to the
    content row.
  - A capsule tapped is taken out and written last in the field, its value
    editable. Backspace with the field empty first takes the head of the
    filter being written, then opens the last capsule.
  - A filter left empty goes. A shortcut left behind is written out (`v:` is
    `kind:video`, `:.pdf` is `ext:pdf`). `app:` stays text: it is the
    phone's question for the applications.
  - The text is still the one truth: the capsules are its drawing.
  - The caret's drag handle takes the field's own colour, so a tap on a
    capsule shows no blue drop under the caret. A selection is still drawn,
    but its two handles are as faint.
- **The status line while searching.** "Searching…" once a search has been
  out 150 ms; never sooner, so a quick answer does not flicker. Found and
  what it cost otherwise; while files are read, only how many were found.
- **Reading inside files in a row of its own** (`InsideRow`), under the name
  field, as the window's content line stands under its query: the reading
  picture, its own input, and under the words how far the reading is. The
  name field holds names and capsules only.
  - The query text stays the one truth. The row is every `content:` term
    without `!`, one to a word, written first in the query, the word being
    typed last and written even empty (`content:kira content:2024 content:
    kira 2024`), so the name field's text, its trailing space with it, is
    the query's end. The empty term is not sent.
  - Each word of the row is a capsule, amber with the reading picture, on
    the field's own ground; a space settles the word being typed into one.
    A tap on a capsule opens it for writing, its × takes the word out of
    the row alone, Backspace with nothing typed opens the last.
  - It opens from "+" → Search inside, from the Search inside capsule, or
    by typing `content:` in the name field, whose words go down to the row.
    The capsule **copies** the name field's plain words to the row and
    leaves them where they are: the files then have the words in their
    names and inside them, fewer than either alone. Filters and excluded
    words are neither moved nor copied. While the row is open the name
    field's settled words are capsules too, drawn plain, each × taking the
    word out of the name field alone. A second tap on the capsule, or the
    row's ×, closes the row; the name field keeps its words.
  - A capsule's × is pressed anywhere in a column as tall as the capsule
    and 40 px wide, the cross drawn small; the rest of the capsule is the
    tap that opens it, and the two never overlap. Nothing is suggested when
    nothing is found: "Nothing found" alone.
  - Its second line while reading: "reading inside: 120 / 450 files" and a
    square, Stop. Stopped from here: "stopped: …" and a triangle, Go on;
    the service's own pause after 15 s unasked: "left halfway: …" and Go
    on. Done: "4 found · 450 files · 2.3 s". The button's place is kept
    when there is none.
  - The second number is a count of the rest of the query, the files the
    reading has to go through.
- **No drag handle under a caret.** Android draws it only where the caret's
  top lies inside the input's parent (`ime_properties`' `clip_rect`), so
  both inputs stand above a parent of no height. The handle is sent off
  the screen; text, caret, selection and touch are as before.
- **"+" at the head of the capsule strip** (`add.rs`). It stays in one
  place there, rather than after the last capsule of the field, where it
  would move with every word typed. A sheet: Kind, Extension, Date, Size, Location, Search
  inside, each with what the query holds of it. A filter opens on its
  choices, counted as the desktop's lens counts them, over the query less
  that filter, and shown once counted so no row moves under the finger:
  - Kind: the desktop's thirteen, those the query's files have.
  - Extension: the ten most common.
  - Date: today, yesterday, 7 days, 30 days, a year (`dm:`).
  - Size: the size lens's five.
  - Location: the disks, then the eight fullest folders of the phone's
    storage.

  A choice writes the desktop's term (`kind:`, `ext:`, `dm:`, `size:`,
  `under:`) and closes the sheet. One the query holds is marked, and a tap
  takes it out. The capsules under the query stay: one tap for the kinds a
  phone holds most is quicker than two.
- **× clears the query**, capsules and content row with it; the keyboard
  stays up. Its place is kept while the query is empty, so the field's
  width never changes. Back on a query still clears it first.
- **Searches remembered** (`past.rs`), in the list every face shares
  (`Settings::history`, `Change::remember`, at most 100). A query is
  remembered when a file it found is opened or previewed, or Enter is
  pressed, never as it is typed. With the field empty and focused, the
  last three, in rows 34 px tall, stand nearest the thumb, under the newest files, "Recent
  searches · Clear history" over them, each drawn as the field draws it:
  the words read inside as amber capsules, filters as capsules, plain
  words — a path among them — as they are; no raw `content:`. A quoted
  value is remembered without the spaces at its ends
  (`field::remembered`). A tap writes one back, capsules and content row
  with it. Its × or a press held half a second forgets one. Setting
  "Remember searches", default on.
- **Text of documents kept**: the service's own cache
  (`scourd::documents`, 1 GB by default) in the app's data folder
  (`files/state/texts`), beside the index. The settings say how many
  documents are kept and how much room they take, offer 256 MB / 1 GB /
  4 GB (`texts_max_mb`), and forget it (`forget-texts`). Two things kept it
  empty on a phone, measured on the emulator:
  - It keeps an encrypted volume's text only in an encrypted cache, and
    where that is not known only from the cache's own volume. Android is
    not `target_os = "linux"`, so nothing was known, and shared storage
    (`/storage/emulated`) is another volume than the app's folder: no
    document was kept. On Android, `/data` and `/storage/emulated` are
    known encrypted (file-based encryption is required since Android 10);
    a card or a stick is still not known (`documents/crypt.rs`).
  - The service writes what it read every five minutes and on the way
    down; Android stops an app without one. The app has it written when a
    reading ends or is stopped (`scourd::keep_texts`).

  The status line says, once a reading ends, how many files came from the
  kept text out of all it searched — documents, films' subtitles,
  databases: "110 found · 4.4 s · 325/414 from the kept text", one part so
  the line fits beside its buttons; "89 read" when nothing was kept yet
  (`scourd::texts_taken`, counted where the service hands them to the
  search). Measured on the phone: 7,155 files in 4.4 s, the second
  search.
- **What a search inside sends** leaves folders and pictures out
  (`found::readable`: `file: !kind:image` after the query): a folder holds
  no text and a picture is never opened (`scour_grep`'s header-only kinds),
  but both were counted, and "7,155 read" was mostly them. Sounds and films
  stay: their tags and subtitles are read. The rows found are the same.
- **Read ahead** (setting, default "While charging"; "Off"). The service's
  `texts_ahead`, the desktop's reading ahead, told by the phone at each
  start (`kept::ahead`). The service reads only while
  `scour_device::charging()` says so (`scourd::read_ahead_only_when`),
  after five minutes without a search, at the desktop's pace. Why on: the
  first `content:sozlesme` on the phone (2311DRK48G, 7,155 files) took
  27.4 s and stopped at the 15 s grant with 2,624 files looked at; the
  same search from the kept text took 1.0 s. Nearly all of the first was
  PDF and Office text taken out by the extractor, CPU work: 113 documents,
  105 s of the readers' time waiting on it. On the charger nobody pays
  that. What it cannot do yet: the app's process lives in the background
  (seen 13 minutes behind Chrome, not frozen; HyperOS's freezer is off),
  but with the screen off the CPU sleeps unless something holds it awake,
  so the reading goes on only while the screen is on. Through the night it
  needs §3's charging `JobService`, a Java class, and goes with it.
- **Four extractors on a phone, not two** (`documents::extractors`: half
  the cores, at most four; a desktop keeps a quarter). Measured on the
  2311DRK48G (MT6897: 4 big cores, 4 small): its 202 PDF, DOC and XLS
  files (709 MB) fed to the APK's own extractor by a program that does what
  the pool does (long-lived processes, one queue, the pool's priority).
  One at a time 50.4 s, two 26.1 and 26.0 s, three 19.1 s, four 15.9 and
  15.7 s, all for the same 50 s of CPU; eight 12.0 s for 61 s of CPU and
  every core. The slowest document, 25 MB, took 5.3 s. The phone's
  searches have four readers, so four is also as many as can be waiting.
- **Typing the content field's words in after a move**: a text the app
  changes itself, or the focus moving between the name field and the
  content row, leaves the keyboard on its old word ("raporx"): Slint's one
  input view restarts the keyboard only when the kind of field changes.
  The app restarts it itself, 60 ms after (`scour_device::restart_input`,
  on the activity: the glue's context is the application, which has no
  focused view). A press anywhere on the name field types in it again.
- **Android's thumbnail folders** (`.thumbnails`, in `DCIM` and `Pictures`)
  are a default skip rule on Android (`platform_defaults`), as `.cache` is on
  the desktop. They filled a search for images with copies.

---

## 9. The road, in steps that each end in something on a phone

0. **A window on a phone.** The APK (`scripts/android-apk`, §6) with
   `minSdk 30`, `targetSdk 37`; an empty `android_main` with the mobile
   `.slint`'s query bar at the bottom: does the APK build here, start, show
   Turkish typing as it is typed (`preedit-text`), sit above the keyboard,
   keep out of the status and gesture bars edge to edge, close on predictive
   Back, pass the 16 KB check. Size of the APK and time to first frame,
   written down.
1. **The crates on Android.** They already compile (§7); make the last
   column right: `target_os = "linux"` arms that only mean "has `/proc`"
   become `any(linux, android)`, the rest stay Linux; `scour-apps`'s Linux arm
   stops matching Android; `scour-config`'s home. `cargo ndk -P 30 check`
   joins `scripts/check`, so it stays so.
2. **The service in the app.** `scourd` as a library; `apps/scour-android`
   wires it on threads, socket in the app's folder, the layers test knows it;
   the JNI door of §1 beside `android_main`. Walk shared storage and the SD
   cards; measure files, seconds and memory on a real phone.
3. **The mobile face.** Query bar, rail, list, the apps strip, the long-press
   sheet and selection, first start, the settings page — as the mock, with
   §8's defaults and every option behind its setting.
4. **Applications.** `scour-apps/src/android.rs`; icons; start; `Runs`.
5. **File actions.** Open, share, copy, trash, rename, delete (§5).
6. **Staying current.** inotify and the MediaStore generation, measured; the
   charging job; then "always" as a `specialUse` service.
7. **Reaching Scour.** The tile, the pinned shortcut, the home role (§6).
8. **Publishing.** Signing, the 16 KB check, GitHub releases, then the
   F-Droid recipe with Skia built from source; Play later (§8, 13).

The order puts the risks first: the keyboard and the new Android's rules
(step 0) and whether the crates build (step 1) decide the rest.

---

## 10. Contacts: read here, never written, never sent

Owner, 5 December: "search the address book too, and which Google account a
person comes from must be plain". A face's piece, on the phone alone: the
core and the desktop know nothing of it.

**Off until turned on** (setting `contacts`, §8, 15). The permission is for
personal data the app is not first for, and Android asks it only on the
person's tap: a switch on the first screen and in the settings, "Search
contacts". On, the system's own window asks (`requestPermissions`). A first
"Don't allow" leaves the switch saying a tap asks once more; a second is
final — Android shows no window again — and the next tap opens the app's
page in the system's settings (`APPLICATION_DETAILS_SETTINGS`). The two are
told apart by `contacts-refused`, set when `shouldShowRequestPermissionRationale`
first says yes: that answer is no both before the first question and after
the last refusal.

**A grant seen is a yes** (owner, 5 December: "I could not search the
address book"). The permission had been given in the system's settings and
the switch here never tapped; both were needed, so nothing was read. A grant
seen after none now turns the search on, wherever it was given
(`book::seen`); "Off" chosen later stands while the grant does. HyperOS
restarts the app when a permission changes, so the 2 s tick does not see it
change: the grant last seen is kept (`contacts-granted`) and compared at
start as well as on each tick.

**Read** (`scour-device/src/android/contacts.rs`), on a thread, when turned
on, at start, and again after 5 minutes while the app is open: `raw_contacts`
(`deleted = 0`) for each raw contact's `account_type` and `account_name`;
`data` for the name, numbers, addresses and companies (four MIME types),
joined by `contact_id` as the contacts app joins them; `AccountManager`'s
authenticators for an account's own label and app. Five people, six
accounts: 52 ms on the emulator.

**Found by** each word: the start of the name or one of its words, the
initials, three digits or more a number holds (`0532` finds `+90 532`), the
start of a company's word, an address, inside the name. Folded as file
names are: a word with no mark finds names with or without (`sukru` is
`Şükrü`), one with a mark finds that spelling.

**Shown** three ways:
- plain words: at most three under the heading "Contacts", between the
  status line and the apps strip; the status line says "No files" when only
  people were found;
- `contact:` (spelled also `kişi:`, `kisi:`, `kişiler:`, `rehber:`,
  `people:`) lists people alone, up to 200, a value naming one account:
  an address, `google`, `whatsapp`, `phone`, `sim`. A phone-only field: the
  service never sees it;
- "+" → "Contacts": all, then each account with its count, written as
  `kişi:ayse.deneme@gmail.com`.

**The account, plainly.** Each person carries a badge per account, all of
them when the contacts app has joined several: Google is the G and the
address (`ayse.deneme@gmail.com`), first; WhatsApp, Telegram, Signal and the
like by name, with the app's icon when it is installed; the phone's own
book "Phone"; a SIM by its name ("SIM1").

**A tap on a person's row** dials them: `ACTION_DIAL` with the number
marked the default (`IS_SUPER_PRIMARY`, else `IS_PRIMARY`), else the only
one; the call is the person's to make. Several numbers and none the
default: a small list just above the row, each number with what it is
(Mobile, Work, the book's own label), and a tap dials it; a tap elsewhere
or Back puts it away. No number: the card. **A tap on the circle** — its
own place, 48 px square, apart from the row's, marked with an i on its
edge — opens the card. Held, the row lists what can be done, as before.

**The card** (page 4), the contact's preview: the name and company, the
accounts with the G and the address, the numbers and addresses (a tap acts,
a long press lists what can be done with that line), and under the thumb
Call, Message, WhatsApp (when the person has a WhatsApp account), E-mail,
Open in contacts. A long press on a person lists the same, as the desktop's
menu lists a file's.

| action | Android |
|---|---|
| Call | `ACTION_DIAL tel:` — the dialler with the number in it; the call is the person's to make |
| Message | `ACTION_SENDTO smsto:` |
| WhatsApp | `ACTION_SENDTO smsto:` with `setPackage("com.whatsapp")`: the chat, never a web page |
| E-mail | `ACTION_SENDTO mailto:` |
| Open in contacts | `ACTION_VIEW content://com.android.contacts/contacts/lookup/<key>/<id>` |
| Copy the number, the address, the name | the clipboard |

Started from the activity: the glue's context is the application, and
Android 9 and later throw when an application starts an activity without a
new task. From the activity, Back comes to Scour.

**The log names a kind, never a person.** What did not start is "a call",
"a message", "WhatsApp", "a mail", "the contacts app", "a copy"; a Java
exception by its class's name alone, since its message can hold the intent's
address. The reader logs how many people and how many account types.

**Read only, held by a test.** `the_address_book_is_only_read` lists every
Java name the reader calls; a new call fails it until it is looked at, and
none of the listed writes (`insert`, `update`, `delete`, `applyBatch`…).
The manifest asks `READ_CONTACTS` and not `WRITE_CONTACTS`.

**Nothing leaves the phone, held by code and tests.** `people::quiet` keeps a
query off the web: one for people alone always, and with contacts searched
any query with a word that names someone in the book — the whole query
need not: `hava sule` holds a name — and any while the book is still being
read. Suggestions ask it before their one fetch (`ask_suggestions`, which
counts the query first, so an older question still waiting is dropped), and
the rows a tap would send out — the web search, an address to open — are
dropped by it; what stays on the phone stays: a sum to copy, a timer, a
number to dial, a settings page. `Does::outward` names each kind of row in
one exhaustive match, so a new kind must say which it is before it builds.
`a_query_naming_a_person_never_goes_to_the_web`
holds the rule, `the_web_is_reached_only_past_the_guard` that the app's one
fetch stands behind it. Found on the emulator: the first rule, a person
only when every word named them, sent `hava sule` to the engine.

**Missed calls** (owner, 7 December: "how do we show missed calls; a good
idea, fitted in well"). Who called stands where people do, while nothing
is typed: a heading, "Missed calls", then at most three callers, the
newest lowest, each as their row in the book when they are in it — badges,
card and all — with "Missed · 2 times · 12 min ago" in red where the
second place is; one not in the book by the name the phone app kept, else
the number, else "Private number". A tap dials the number that called
(the call is the person's to make); the circle opens their card, or for
one not in the book what can be done; held, Call, Message, WhatsApp, Open
the call log, Copy the number. Typed, a person who called carries the same
red line in the people's block, whatever the words found.

Two layers, setting 19:
- **How many**, the default: no permission beyond the listener of §2,
  which counts the phone app's notifications in the category
  `missed_call` and reads none of their words. A line where the answers
  stand, "4 missed calls · See them in the phone app", a tap opening its
  list (`ACTION_VIEW` of `vnd.android.cursor.dir/calls`, else the
  dialler). Gone with the notification: seen, called back, cleared.
- **Who called**: the call log (`READ_CALL_LOG`), asked as contacts are —
  the system's window on the choice, its second refusal sending to the
  app's page, a grant seen choosing it (`calls::seen`), a settings file
  never choosing it. The last week of calls is read (`scour_device::calls`,
  `date>=?`, six columns) at start, when the listener's count moves, when
  the window is back in front, and every 15 s while it is in front. A
  missed call waits while the phone app has not marked it seen (`NEW`)
  and no call was answered or made with that number since; a caller's are
  one, by the number's last ten digits (`+90 532 …` is `0532 …`). The log
  names how many calls and callers, never who. With callers shown the
  count's line is not; with none read while the notification still
  counts, it is.

**Unread messages** (owner, 8 December: "arama bildirimi gibi sms
bildirimi de alabilsek iyiydi"), the same two layers, setting 20, its block
above the callers' under "Unread messages": a sender a row, "2 unread
messages · 5 min ago" in red, the newest lowest. **How many** counts the
notifications of the messaging app the person chose, a line opening it
(`Intent.makeMainSelectorActivity` of `CATEGORY_APP_MESSAGING`). **Who
wrote** reads the inbox (`READ_SMS`, `content://sms/inbox`, `read=0 AND
date>=?`, the last week) for two columns, `address` and `date`: never a
message's words, held by a test (`the_messages_words_are_never_read`). A
sender is a number's last ten digits, or a name a sender gives itself (a
bank's) as written; a tap opens the conversation with a number
(`smsto:`), the messaging app for a name. Read in the messaging app, a
message is no longer waiting. A person in the book whose message waits
carries the note when typed, unless a missed call of theirs says more.
Only the platform's messages: WhatsApp's and Telegram's are their own
(owner, 7 December: "telefon ne destekliyorsa o olsun").

Google Play gives `READ_CALL_LOG` and `READ_SMS` only to an app that is
the phone's default dialler or messaging app: a Play build keeps the
first layer of each. Read only, held by a
test as the book is (`the_call_log_is_only_read`); the manifest asks to
read it and not to write it.

**Tried** on the emulator (Android 16) with five people in six accounts —
two Google, WhatsApp, Telegram, the phone, SIM1 — two of them joined from
two accounts: the switch and both refusals, `sukru`, `contact:`, the
account filter, the card, a long press, each action, and suggestions on.
On the owner's phone only screenshots, once he has given the permission.

---

## 11. Ideas taken from a launcher

KISS, a small Android launcher, answers from one search field what a phone
is asked most: a sum, a timer, a number, a setting, an app by a loose name.
Its code is GPL-3.0 and Scour's is MIT/Apache-2.0, so nothing of it is
copied — no code, text or icon; only the ideas, each written here anew.

| | Idea | State | Default, and why |
|---|---|---|---|
| A1 | A sum above the apps, `%` as a calculator reads it (`80+20%` = 96); a tap copies | done | on: it was already there; `%` is `scour_websearch::evaluate_with_percent`, a second function, so the desktop's `evaluate` reads as before |
| A2 | A timer, `5m`, `1h 30m`, `45s`, `5dk`, `1sa 30dk` → the clock's `SET_TIMER`, which shows it running | done | on: nothing leaves the phone; `SET_ALARM` is granted at install, nothing asked |
| A3 | A phone number → "Call …", the dialler with it in it, nothing called | done | on: ten digits or more, or seven after `+`, so a year, a date or a file's number is not taken for one |
| A4 | An address → "Open …" | done | on: it was already there (`scour_websearch::offer`) |
| B | A settings page by its words, in Turkish and English: Wi-Fi, Bluetooth, pil, ekran, depolama, geliştirici, uçak modu, ses, erişilebilirlik, uygulamalar… | done | on: three at most, a word written whole first; a page the phone lacks opens the settings' first page |
| C1 | Aliases by role: telefon/ara, mesaj/sms, saat/alarm/sayaç, mağaza/market, tarayıcı/web/internet, posta/eposta, rehber/kişiler; also kamera, galeri, hesap makinesi, harita, takvim, müzik, dosyalar | done | on: the system is asked which apps answer each role — `DIAL tel:`, `SHOW_ALARMS`, `STILL_IMAGE_CAMERA`, the `APP_*` categories — so the words follow whatever app plays it, not a package. A role ranks below a name's own word, above a word inside one; two letters at least |
| C2 | A loose name as the last resort: `ffx` Firefox, `wtsp` WhatsApp, `ytb` YouTube | done | on: lowest of all, three letters at least, the first beginning the name or one of its words — `fx` is not Netflix. Phone side only (`scour_ui::apps::order_with`), the desktop's order unchanged |
| C3 | An app's shortcuts in its sheet, under Open; started by `LauncherApps.startShortcut` | done | Android gives them to the home app only. Otherwise an app whose manifest declares some shows one line, "Shortcuts: make Scour the home app", which opens the system's choice. The manifest now lets Scour be chosen (`HOME`); installing chooses nothing, the emulator's home stayed the Pixel launcher |
| D1 | Hide an app, from its sheet; "Hidden" in the settings, a tap brings one back | done | none hidden. Hidden is gone from the strip, the list, `app:` and the search alike, and no longer pinned |
| D2 | Rename an app, tag it; `tag:banka` or `etiket:banka`, `tag:` alone every tagged app; "+" has a Tags row, each tag with its count | done | none. A given name is shown and found, its own name still finds it, an empty one gives it back. Tags are words apart, folded as names are. Every choice is a line of `apps.tsv` beside the settings |
| D3 | Pin an app: first in the strip while nothing is typed, in the order pinned | done | none pinned |
| D4 | What the strip shows after the pinned: recent, frequent, both, frozen; an app kept out of the history from its sheet, listed in the settings | done | both, weighed as before: nothing changes for one who never opens the setting. Frozen counts no start more |
| D5 | One app found and nothing else: it starts by itself | done | off: a launcher that starts something unasked surprises, a letter too many starts the wrong one. On, it waits for a query that grew — two letters at least, taking letters back never starts anything — with no file, person or answer of the phone's beside it; the web's rows, offered to almost any word, do not count |
| E1 | An old-style icon (not adaptive) drawn on a plain tile of the system's own shape, the glyph inset 17% | done | always: a white glyph on the light ground was a blank square (a compass app's). The tile is the light fill, or the dark ink when the glyph is mostly light (mean lightness above 0.75); the shape is an adaptive icon of that colour, so it follows the phone's mask. Icons are cached anew (`app-icons-2`), the old folder removed |
| E2 | The keyboard up at start, a setting; a flick in a list puts it away | done | up: Scour is opened to type in. A flick in the found files, the people or the shelf moves the focus off the field, which closes the keyboard; a tap still opens what it hits |
| E3 | A web engine of one's own: "Your own…" in the engine list asks an address with `%s` | done | none. Only `http(s)` with a `%s` is taken; shown by its host. A tap sends the words there; suggestions, when on, still come from the fallback engine, whose answer format is known |
| E4 | Settings written to a file and read back: "Settings file" on the settings page, `Download/scour-settings.txt` | done | nothing written until asked. Without Java there is no file picker, and the app reads the storage whole already, so one name in one place, scanned so a computer sees it. Reading takes the choices and the apps' sheets; what is this phone's stays — the first screen's, the address book's answers, and the two consents, suggestions and the address book: a file never turns on what sends letters away or reads people |
| F | Gestures and the wallpaper | note | only once Scour is the home app, which is the person's choice in the system's settings and never made by installing: until then the home screen's own gestures and wallpaper are the launcher's, and Scour has nothing to draw them on |

A sum, a timer or a number is not a question for the web: the row that would
search for it is not drawn, so a number typed is not sent with the
suggestions either.


---

## 12. Scour as another app's file picker

An app that asks for a file — a browser's `<input type=file>`, a messenger's
"attach" — can be answered by Scour: the capsules and the query language
find it, a tap hands it back.

**How it is reached.** Measured on the owner's phone (Android 16, HyperOS 3,
Chrome 158), from a page with eight file inputs:

| the input | what Chrome starts | where Scour is |
|---|---|---|
| no `accept`, `.pdf` with `multiple`, `.txt,.docx`, `audio/*`, `image/*,.pdf` | the system chooser | not in it. The chooser shows the camera or the recorder where they may and "Photos and videos", the photo picker's `GET_CONTENT`, and nothing else, though sixteen activities answer `GET_CONTENT */*` here; with neither it starts the photo picker without a sheet. For a type that is not a picture the photo picker passes the request on to Files (DocumentsUI), whose drawer, "Open from", lists every app that answers `GET_CONTENT`: Scour (dev) is there, by its name among X-plore, Drive, the gallery, iScanner |
| `image/*`, `video/*`, `image/png` with `multiple` | the photo picker, by name, no chooser | behind its ⋮: "Browse…" opens Files with the same request, and its drawer lists Scour (tried with `image/*`) |
| an app's own `GET_CONTENT`, no chooser | Files: system, priority 100 | in its drawer, as above |
| `OPEN_DOCUMENT` | Files, by the same priority | not as an app: Files lists only roots — document providers — for it. Scour is one, `Shelf`, below |

So a pick is the drawer's ≡, Scour, the file; for a picture or a film the
photo picker's ⋮ and "Browse…" first. An app that lists files of its own
and never asks Android is out of reach either way. The order of the drawer is
the apps' names: X-plore calls its picker "Dosya seç", "choose file", and
is first.

**What answers.** `Pick`, a `NativeActivity` of its own in a process of its
own (`android:process=":pick"`), with the launcher's library. Slint's event
loop proxy is one per process and the latest window takes it: a picker
beside a running launcher in one process would leave the launcher's window
deaf to its answers. Its own process also ends with the pick
(`Process.killProcess` once it finishes), which lets go of the index if the
picker was the one serving it; the launcher, finding no service on the
socket at its next tick, serves again. An older picker still open is
finished when a new one starts. Its filters: `GET_CONTENT` and
`OPEN_DOCUMENT` (`OPENABLE`, `*/*`), and `PICK` for pictures, video and
sound and their `vnd.android.cursor.dir` types.

**What is asked.** The action; `EXTRA_MIME_TYPES`, else the intent's type;
`EXTRA_ALLOW_MULTIPLE`; who asked, by `getCallingPackage` — through Files'
forward (`FLAG_ACTIVITY_FORWARD_RESULT`) still the browser — and its label.
The types become a capsule before the cursor, which its × takes away: the
type is a suggestion, and what is chosen is given whatever it is.

| asked | capsule |
|---|---|
| `image/*`, `video/*`, `audio/*`, their cursor types | `kind:image`, `kind:video`, `kind:audio` |
| a type: `application/pdf` | `ext:pdf` — a table of thirty-odd types (`pick.rs`), then Android's `MimeTypeMap` |
| several: `image/*`, `application/pdf` | `kind:image\|ext:pdf` |
| `*/*`, `application/octet-stream`, a type no table knows, `x/*` but the three | none |

**What goes back.** `content://<package>.files/storage/emulated/0/…`, served
by `Given`, a `ContentProvider` of ours: not exported, a grant for each
address, read only, a regular file whose real path lies under `/storage/`
and nothing else; a query answers its name, size, type and date. One file in
`setData`, several in a `ClipData`; `FLAG_GRANT_READ_URI_PERMISSION`, and the
persistable flag for `OPEN_DOCUMENT`. Never `file://`.

**The face.** A bar over the list: × (cancel), "Choose files for Chrome",
and where several may be chosen a "Choose" button, dim until one is. One
file asked: a tap gives it. Several: every file row has a box at its end
that a tap ticks, and the bar counts, "3 files chosen". A folder tapped is
searched in. A long press previews, and the preview's action is "Choose".
Back closes the keyboard first, then gives nothing (`RESULT_CANCELED`). No
apps, no web rows, no address book, no welcome; the search is remembered only
when something was typed besides the type's capsule.

**Tried** on the phone, files of the test's own in `Download/`:

| the input | what happened |
|---|---|
| `.txt,.docx` | the capsule "TXT, DOCX" already placed, 53 found in 2.4 ms; `scour-secici` typed, the one `.txt` tapped: uploaded, 47 bytes, `text/plain`, the same SHA-256 |
| `.pdf`, `multiple` | "PDF" placed; three ticked, "Choose": three uploaded, 600 bytes each, `application/pdf`, the same SHA-256 |
| `.pdf`, `multiple`, with the boxes | three empty boxes; two ticked, the bar "2 files chosen", "Choose": those two uploaded |
| Back | the keyboard down, then Chrome with nothing chosen; the picker's process gone |
| × | Chrome with nothing chosen, the process gone |

**A place in Files: `Shelf`.** For the `OPEN_DOCUMENT` callers, who are
shown no apps, Scour is also a document provider: a root in Files' drawer,
"Scour", beside the phone's storage and Drive. Its top is the newest files,
two hundred, nothing hidden, of the types asked where Files says them; a
folder found opens as the disk lists it. Files' search box on that root is
a Scour query — `ext:pdf size:>1mb`, `kind:image dm:7d` — and its chips
are put into the same words: a type as the capsule above, a size
`size:>N`, a date `dm:>YYYY-MM-DD`. Beneath each name, the folder it is
in. A picture is its own thumbnail.

- **Who may ask.** Only the system's chooser (`MANAGE_DOCUMENTS`); the app
  that asked is given the files chosen, by Files. Read only, and only what
  lies under `/storage/`, as `Given`.
- **A document's id is its path**, as the phone's own storage root does; the
  top's id, `scour`, is no path.
- **The search is the library's**, a native method `Shelf.ask` crossing to
  `shelf.rs`, then to the service's socket as every face asks it. The
  provider runs in a process of its own (`:shelf`): there no activity's glue
  tells the library the application, so the first call does
  (`ndk_context`), once, and starts the service if no one serves it — the
  launcher takes it back as it does from the picker. A search waits up to
  eight seconds for a service just started; none answering is an empty
  list.
- **What Files draws, not Scour:** no capsules, no preview of ours, its own
  sort over the rows given.

**Tried**, files of the test's own:

| where | what happened |
|---|---|
| the Redmi (Android 13, AOSP), `OPEN_DOCUMENT` for `application/pdf` from the shell | "Scour (dev)" with its icon on Files' first page, under "Browse files in other apps"; opened, its top empty — the storage not granted there, so the index held 39 folders and no file; its search, `Download`, found the folder, from the launcher's service in the other process |
| the owner's phone (Android 16, HyperOS), the same | there too; opened, the newest files, the test's own first; `scour-secici ext:pdf` typed in Files' search: the three PDFs. Files does not say the types asked for to the top: it greys what does not match |
| the same, Chrome's `.txt,.docx` input | Files, its drawer: "Scour (dev)" one row with two doors — the name opens the place, the arrow beside it the app, as Drive's do. The place, `scour-secici ext:txt`, the one file tapped: uploaded, 47 bytes, `text/plain`, the same SHA-256, Chrome reading it through `content://….shelf/document/…` |

The top leaves out what is hidden (`!/.`): a `.nomedia` was among the
newest.
